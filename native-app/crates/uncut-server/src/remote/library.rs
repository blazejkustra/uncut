//! The media of the project that is open on a server: footage is read there by byte ranges, and what
//! is made of it comes over in small files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use tokio::runtime::Runtime;
use uncut_analysis::vision::{Shelf, name_of};
use uncut_core::Envelope;
use uncut_core::clip_box::Rect;
use uncut_core::effects::Cutout;
use uncut_core::source::ReversedRange;
use uncut_core::vision::STEP_SECONDS;
use uncut_engine::MediaLibrary;
use uncut_media::{Filmstrip, Matte, MediaAddress, Peaks};
use uncut_model::{Id, Project};
use uncut_protocol::{
    Client, Nothing, ProjectSnapshot, ProjectSubscribe, ProxyPhase, ProxyState, ProxyStates,
    Subscription, subscribe,
};

use super::Place;
use super::mirror::{Kept, Mirror};

/// How long a file that may change is taken as it is.
const LASTS: Duration = Duration::from_secs(2);
/// What was seen in footage is named after the version of the footage.
const SEEN_LASTS: Duration = Duration::from_secs(20);
/// What was made of footage changes only with the footage.
const MADE_LASTS: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct RemoteFootage {
    inner: Arc<Inner>,
    /// Whether an answer waits for the server. The player never does, and is told of changes.
    waits: bool,
}

struct Inner {
    place: Place,
    mirror: Arc<Mirror>,
    known: Arc<Mutex<Known>>,
    uses_proxies: AtomicBool,
    levels: Mutex<HashMap<Id, (Kept, Arc<Envelope>)>>,
    seen: Shelf,
    news: Mutex<Vec<Subscription>>,
    runtime: Mutex<Option<Runtime>>,
}

#[derive(Default)]
struct Known {
    /// The media whose files are drawn from their text.
    drawings: HashSet<Id>,
    media: HashSet<Id>,
    small: HashSet<Id>,
    backwards: HashSet<(Id, u64, u64)>,
}

impl Known {
    fn learn_project(&mut self, project: &Project) {
        self.media
            .extend(project.media.iter().map(|media| media.id.clone()));
        let drawings = project.media.iter().filter(|media| {
            let ending = Path::new(&media.path).extension();
            ending.is_some_and(|ending| ending.eq_ignore_ascii_case("svg"))
        });
        self.drawings = drawings.map(|media| media.id.clone()).collect();
    }

    fn learn_copies(&mut self, states: &[ProxyState]) {
        self.small.clear();
        self.backwards.clear();
        for copy in states.iter().filter(|copy| copy.phase == ProxyPhase::Done) {
            if let Some(part) = copy.reverse {
                let part = (copy.media_id.clone(), part.from as u64, part.to as u64);
                self.backwards.insert(part);
            } else if copy.vision.is_none() {
                self.small.insert(copy.media_id.clone());
            }
        }
    }
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RemoteFootage {
    /// Follows the project that `client` has open.
    pub fn new(place: Place, client: &Arc<dyn Client>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("uncut-remote-files")
            .enable_all()
            .build()?;
        let known = Arc::<Mutex<Known>>::default();
        let news = follow(client, &known);
        let inner = Inner {
            mirror: Mirror::new(place.clone(), runtime.handle().clone())?,
            place,
            known,
            uses_proxies: AtomicBool::new(true),
            levels: Mutex::default(),
            seen: Shelf::default(),
            news: Mutex::new(news),
            runtime: Mutex::new(Some(runtime)),
        };
        Ok(Self {
            inner: Arc::new(inner),
            waits: false,
        })
    }

    /// The same for a thread that draws one picture and may wait for all it needs.
    pub fn waiting(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            waits: true,
        }
    }

    /// Whenever a file came that the player asked for before.
    pub fn when_changed(&self, tell: Box<dyn Fn() + Send + Sync>) {
        self.inner.mirror.when_changed(tell);
    }

    pub fn set_uses_proxies(&self, uses: bool) {
        self.inner.uses_proxies.store(uses, Ordering::Relaxed);
    }

    /// Blocks, as all that follow.
    pub fn poster(&self, media: &str) -> Option<PathBuf> {
        self.made_now("poster", media).map(|kept| kept.file)
    }

    pub fn filmstrip(&self, media: &str) -> Option<Filmstrip> {
        let kept = self.made_now("strip", media)?;
        Some(Filmstrip {
            layout: serde_json::from_str(&kept.layout?).ok()?,
            picture: kept.file,
        })
    }

    pub fn peaks(&self, media: &str) -> Option<Peaks> {
        let kept = self.made_now("peaks", media)?;
        Peaks::from_json(&fs::read(kept.file).ok()?)
    }

    /// The picture of a media of any project, by its id in `media.recent`.
    pub fn recent(&self, id: &str) -> Option<PathBuf> {
        let path = format!("/media/recent-thumb/{}", encoded(id));
        Some(self.inner.mirror.wait_for(&path, MADE_LASTS)?.file)
    }

    /// The picture of a second of a clip that the search knows.
    pub fn moment(&self, fingerprint: &str, second: u32) -> Option<PathBuf> {
        let path = format!("/media/footage-thumb/{}/{second}", encoded(fingerprint));
        Some(self.inner.mirror.wait_for(&path, MADE_LASTS)?.file)
    }

    /// A sound of the library, by its id there.
    pub fn sound(&self, id: &str) -> Option<PathBuf> {
        let (kind, id) = id.split_once(':')?;
        let id = encoded(id);
        let path = match kind {
            "sfx" => format!("/media/sfx/{id}"),
            "folder" => format!("/library/folder/{id}"),
            source => format!("/library/preview/{}/{id}", encoded(source)),
        };
        Some(self.inner.mirror.wait_for(&path, MADE_LASTS)?.file)
    }

    fn made_now(&self, kind: &str, media: &str) -> Option<Kept> {
        let path = format!("/media/made/{kind}/{}", encoded(media));
        self.inner.mirror.wait_for(&path, MADE_LASTS)
    }

    fn made(&self, what: &str, lasts: Duration) -> Option<Kept> {
        let path = format!("/media/made/{what}");
        if self.waits {
            self.inner.mirror.wait_for(&path, lasts)
        } else {
            self.inner.mirror.look(&path, lasts)
        }
    }

    fn at(&self, path: &str) -> MediaAddress {
        MediaAddress::Url {
            url: self.inner.place.address.at(path),
            token: Some(self.inner.place.token.clone()),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        locked(&self.inner.known)
    }
}

fn follow(client: &Arc<dyn Client>, known: &Arc<Mutex<Known>>) -> Vec<Subscription> {
    let of_project = Arc::clone(known);
    let of_copies = Arc::clone(known);
    vec![
        subscribe::<ProjectSubscribe>(client, Nothing {}, move |project| {
            if let Ok(Some(ProjectSnapshot { project, .. })) = project {
                locked(&of_project).learn_project(&project);
            }
        }),
        subscribe::<ProxyStates>(client, Nothing {}, move |states| {
            if let Ok(states) = states {
                locked(&of_copies).learn_copies(&states);
            }
        }),
    ]
}

fn encoded(text: &str) -> String {
    utf8_percent_encode(text, NON_ALPHANUMERIC).to_string()
}

fn step_at(seconds: f64) -> u32 {
    (seconds / STEP_SECONDS + 1e-6).floor().max(0.0) as u32
}

fn read_levels(file: &Path) -> Option<Envelope> {
    let sent: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let levels = sent["db"].as_array()?.iter();
    let levels = levels.map(|level| level.as_f64().map(|level| level as f32));
    Some(Envelope::new(
        sent["rate"].as_f64()?,
        levels.collect::<Option<_>>()?,
    ))
}

impl MediaLibrary for RemoteFootage {
    fn original(&self, media: &Id) -> Option<MediaAddress> {
        if self.known().drawings.contains(media) {
            let drawing = self.made(&format!("drawing/{}", encoded(media)), LASTS)?;
            return Some(MediaAddress::File(drawing.file));
        }
        let is_listed = self.known().media.contains(media);
        is_listed.then(|| self.at(&format!("/media/file/{}", encoded(media))))
    }

    fn proxy(&self, media: &Id) -> Option<MediaAddress> {
        let uses = self.inner.uses_proxies.load(Ordering::Relaxed);
        let is_there = uses && self.known().small.contains(media);
        is_there.then(|| self.at(&format!("/media/proxy/{}", encoded(media))))
    }

    fn reversed(&self, media: &Id, part: ReversedRange) -> Option<MediaAddress> {
        let (from, to) = (part.from as u64, part.to as u64);
        let is_there = self.known().backwards.contains(&(media.clone(), from, to));
        is_there.then(|| self.at(&format!("/media/proxy/{}/{from}-{to}", encoded(media))))
    }

    fn matte(&self, media: &Id, cutout: &Cutout, seconds: f64) -> Option<Arc<Matte>> {
        let (needs, step) = (name_of(cutout.needs()), step_at(seconds));
        let what = format!("matte/{}/{needs}/{step}", encoded(media));
        self.inner
            .seen
            .matte_in(&self.made(&what, SEEN_LASTS)?.file, seconds)
    }

    fn faces(&self, media: &Id, seconds: f64) -> Option<Vec<(u32, Rect)>> {
        let what = format!("faces/{}/{}", encoded(media), step_at(seconds));
        let faces = self
            .inner
            .seen
            .faces_in(&self.made(&what, SEEN_LASTS)?.file)?;
        Some(faces.at(seconds))
    }

    fn envelope(&self, media: &Id) -> Option<Arc<Envelope>> {
        let kept = self.made(&format!("levels/{}", encoded(media)), SEEN_LASTS)?;
        let mut levels = locked(&self.inner.levels);
        if let Some((_, known)) = levels.get(media).filter(|(of, _)| *of == kept) {
            return Some(Arc::clone(known));
        }
        let read = Arc::new(read_levels(&kept.file)?);
        levels.insert(media.clone(), (kept, Arc::clone(&read)));
        Some(read)
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        let name: Vec<_> = name.split('/').map(encoded).collect();
        let kept = self.made(&format!("graphic/{}", name.join("/")), LASTS)?;
        Some(kept.file)
    }

    fn brand_fonts(&self) -> Vec<PathBuf> {
        let listed = self.made("fonts", LASTS);
        let listed = listed.and_then(|kept| fs::read(kept.file).ok());
        let listed = listed.and_then(|text| serde_json::from_slice::<Vec<Value>>(&text).ok());
        let listed = listed.unwrap_or_default().into_iter().enumerate();
        let fonts = listed.filter_map(|(place, font)| {
            let name = encoded(font[0].as_str()?);
            Some(self.made(&format!("font/{place}/{name}"), LASTS)?.file)
        });
        fonts.collect()
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        locked(&self.news).clear();
        if let Some(runtime) = locked(&self.runtime).take() {
            runtime.shutdown_background();
        }
    }
}
