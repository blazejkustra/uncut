//! The media of the open project, for the window and the player of this process: where the files
//! are, and the pictures and peaks made of them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use uncut_analysis::vision::{SeenFiles, Shelf};
use uncut_core::Envelope;
use uncut_core::clip_box::Rect;
use uncut_core::effects::Cutout;
use uncut_core::source::ReversedRange;
use uncut_core::vision::Need;
use uncut_engine::MediaLibrary;
use uncut_media::probe::probe_file;
use uncut_media::tools::Tools;
use uncut_media::{
    Filmstrip, Matte, MediaAddress, MediaKind, Peaks, Poster, StripOf, file_key, find_filmstrip,
    find_poster, make_filmstrip, make_poster, waveform_json,
};
use uncut_model::{Id, Media};

use crate::copies::Copies;
use crate::levels::Levels;
use crate::library::{fonts_of, graphics_file};
use crate::service::{Shown, ShownMedia};

/// Follows the project that is open. Nothing here waits for the project's thread.
#[derive(Clone)]
pub struct Footage(Arc<Inner>);

struct Inner {
    shown: Arc<Shown>,
    copies: Arc<Copies>,
    tools: Tools,
    /// One strip at a time: each decodes a whole file.
    strips: Mutex<()>,
    uses_proxies: AtomicBool,
    levels: Levels,
    seen: Shelf,
}

impl Footage {
    pub(crate) fn new(shown: Arc<Shown>, copies: Arc<Copies>, tools: Tools) -> Self {
        Self(Arc::new(Inner {
            shown,
            copies,
            tools,
            strips: Mutex::default(),
            uses_proxies: AtomicBool::new(true),
            levels: Levels::default(),
            seen: Shelf::default(),
        }))
    }

    /// Whether the player may be given smaller copies.
    pub fn set_uses_proxies(&self, uses: bool) {
        self.0.uses_proxies.store(uses, Ordering::Relaxed);
    }

    /// The small picture of a video or an image, made now when there is none. Blocks.
    pub fn poster(&self, media: &str) -> Option<PathBuf> {
        let shown = self.0.shown.media(media)?;
        let path = shown.path();
        let mut poster = Poster {
            project: &shown.folder,
            media_id: &shown.media.id,
            path: &path,
            kind: shown.media.kind,
            seconds: None,
            colour: None,
        };
        find_poster(&poster).or_else(|| {
            poster.seconds = seconds_of(&shown.media);
            make_poster(&self.0.tools, &poster).ok().flatten()
        })
    }

    /// The frames along a video, when they were made before.
    pub fn filmstrip(&self, media: &str) -> Option<Filmstrip> {
        let shown = self.0.shown.media(media)?;
        find_filmstrip(&strip_of(&shown, &shown.path(), 0.0))
    }

    /// Makes them, one video after another. Blocks for seconds, for minutes with long footage, and
    /// ends without them when the project is closed.
    pub fn make_filmstrip(&self, media: &str) -> Option<Filmstrip> {
        let shown = self.0.shown.media(media)?;
        if shown.media.kind != MediaKind::Video {
            return None;
        }
        let path = shown.path();
        let seconds = seconds_of(&shown.media).or_else(|| {
            let probe = probe_file(&self.0.tools, &path).ok()?;
            probe.duration_seconds
        });
        let strip = strip_of(&shown, &path, seconds.filter(|seconds| *seconds > 0.0)?);
        let _one = self.0.strips.lock().unwrap_or_else(PoisonError::into_inner);
        make_filmstrip(&self.0.tools, &strip, &shown.work)
            .inspect_err(|error| tracing::info!("no filmstrip of {media}: {error}"))
            .ok()
    }

    /// How loud a media is along its length. `None` without sound. Blocks.
    pub fn peaks(&self, media: &str) -> Option<Peaks> {
        Peaks::from_json(&self.peaks_json(media)?)
    }

    pub(crate) fn peaks_json(&self, media: &str) -> Option<Vec<u8>> {
        let shown = self.0.shown.media(media)?;
        let text = waveform_json(
            &self.0.tools,
            &shown.folder,
            media,
            &shown.path(),
            &shown.work,
        );
        text.ok()?
    }

    pub(crate) fn path(&self, media: &str) -> Option<PathBuf> {
        self.0.shown.media_file(media)
    }

    /// The file with the mattes of one step, when somebody has looked there.
    pub(crate) fn matte_file(&self, media: &str, needs: Need, step: u32) -> Option<PathBuf> {
        let place = self.seen(media)?.mattes(needs, step);
        place.is_file().then_some(place)
    }

    /// The file with the faces of the part of a video that a step is in.
    pub(crate) fn faces_file(&self, media: &str, step: u32) -> Option<PathBuf> {
        let known = self.seen(media)?.known_faces();
        let mut covering = known.into_iter().filter(|(steps, _)| steps.contains(&step));
        covering.next().map(|(_, place)| place)
    }

    fn seen(&self, media: &str) -> Option<SeenFiles> {
        let shown = self.0.shown.media(media)?;
        let key = file_key(&shown.path()).ok()?;
        Some(SeenFiles {
            project: shown.folder,
            media: media.to_owned(),
            key,
        })
    }
}

impl ShownMedia {
    fn path(&self) -> PathBuf {
        self.folder.join(&self.media.path)
    }
}

fn strip_of<'a>(shown: &'a ShownMedia, path: &'a Path, seconds: f64) -> StripOf<'a> {
    let probe = shown.media.probe.as_ref();
    StripOf {
        project: &shown.folder,
        media_id: &shown.media.id,
        path,
        seconds,
        colour: probe.and_then(|probe| probe.colour.as_ref()),
    }
}

fn seconds_of(media: &Media) -> Option<f64> {
    let probe = media.probe.as_ref()?;
    let (frames, fps) = (probe.frames?, probe.fps?);
    (fps > 0.0).then_some(frames / fps)
}

impl MediaLibrary for Footage {
    fn original(&self, media: &Id) -> Option<MediaAddress> {
        self.0.shown.media_file(media).map(MediaAddress::File)
    }

    fn proxy(&self, media: &Id) -> Option<MediaAddress> {
        let uses = self.0.uses_proxies.load(Ordering::Relaxed);
        let copy = uses.then(|| self.0.copies.small(media)).flatten();
        copy.map(MediaAddress::File)
    }

    fn reversed(&self, media: &Id, part: ReversedRange) -> Option<MediaAddress> {
        let copy = self.0.copies.backwards(media, part);
        copy.map(MediaAddress::File)
    }

    fn matte(&self, media: &Id, cutout: &Cutout, seconds: f64) -> Option<Arc<Matte>> {
        let shown = self.0.shown.media(media)?;
        let of = (&*shown.folder, media.as_str(), &*shown.path());
        self.0.seen.matte(of, cutout.needs(), seconds)
    }

    fn faces(&self, media: &Id, seconds: f64) -> Option<Vec<(u32, Rect)>> {
        let shown = self.0.shown.media(media)?;
        let of = (&*shown.folder, media.as_str(), &*shown.path());
        self.0.seen.faces(of, seconds)
    }

    fn envelope(&self, media: &Id) -> Option<Arc<Envelope>> {
        let shown = self.0.shown.media(media)?;
        self.0.levels.of(&shown.folder, &shown.path())
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        let folder = self.0.shown.folder()?;
        graphics_file(&folder, name)
    }

    fn brand_fonts(&self) -> Vec<PathBuf> {
        let folder = self.0.shown.folder();
        folder.map(|folder| fonts_of(&folder)).unwrap_or_default()
    }
}
