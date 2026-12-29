//! Pictures and peaks of the media, fetched on workers and kept while there is room.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui::{AppContext as _, Context, Entity, RenderImage, SharedString};
use image::{Frame, RgbaImage};

use crate::host::{Artwork, Found, Peaks, Pixels, ProjectCard};
use crate::session::{Edited, Session, Switched};

const WORKERS: usize = 3;
/// About 60 MB of filmstrip.
const MOST_FRAMES: usize = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Of {
    Media,
    Recent,
    Moment,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FrameKey {
    of: Of,
    media: SharedString,
    /// Thousandths of a second. None is the poster, which has one size.
    at: Option<i64>,
    height: u32,
}

impl FrameKey {
    fn new(media: &str, seconds: f64, height: u32) -> Self {
        Self {
            of: Of::Media,
            media: media.to_string().into(),
            at: Some((seconds * 1000.0).round() as i64),
            height,
        }
    }

    fn poster(media: &str) -> Self {
        Self {
            of: Of::Media,
            media: media.to_string().into(),
            at: None,
            height: 0,
        }
    }

    fn recent(id: &str) -> Self {
        Self {
            of: Of::Recent,
            ..Self::poster(id)
        }
    }

    fn moment(fingerprint: &str, second: u32) -> Self {
        Self {
            of: Of::Moment,
            ..Self::new(fingerprint, f64::from(second), 0)
        }
    }

    /// Blocks.
    fn fetch(&self, artwork: &dyn Artwork) -> Kept<Arc<RenderImage>> {
        let at = self.at.unwrap_or(0);
        let small = match self.of {
            Of::Media if self.at.is_some() => return self.fetch_frame(artwork, at),
            Of::Media => artwork.poster(&self.media),
            Of::Recent => artwork.recent(&self.media),
            Of::Moment => artwork.moment(&self.media, (at / 1000) as u32),
        };
        Kept::of(small.and_then(picture))
    }

    fn fetch_frame(&self, artwork: &dyn Artwork, at: i64) -> Kept<Arc<RenderImage>> {
        match artwork.frame(&self.media, at as f64 / 1000.0, self.height) {
            Found::Here(pixels) => Kept::of(picture(pixels)),
            Found::Meanwhile(pixels) => Kept::Meanwhile(pixels.and_then(picture)),
            Found::Missing => Kept::Missing,
        }
    }
}

enum Kept<T> {
    Wanted,
    Missing,
    /// Until the frames of its media are made.
    Meanwhile(Option<T>),
    Here(T),
}

impl<T: Clone> Kept<T> {
    fn get(&self) -> Option<T> {
        match self {
            Self::Here(value) => Some(value.clone()),
            Self::Meanwhile(value) => value.clone(),
            Self::Wanted | Self::Missing => None,
        }
    }

    fn into_value(self) -> Option<T> {
        match self {
            Self::Here(value) => Some(value),
            Self::Meanwhile(value) => value,
            Self::Wanted | Self::Missing => None,
        }
    }

    #[cfg(feature = "driver")]
    fn is_wanted(&self) -> bool {
        matches!(self, Self::Wanted)
    }

    fn of(value: Option<T>) -> Self {
        value.map_or(Self::Missing, Self::Here)
    }
}

#[derive(Clone)]
pub struct Card {
    pub seconds: f64,
    pub picture: Option<Arc<RenderImage>>,
}

pub struct Pictures {
    artwork: Arc<dyn Artwork>,
    /// Media the service knows. One that was just added shows before the service has heard of it,
    /// and nothing can be made of it until then.
    listed: HashSet<SharedString>,
    frames: HashMap<FrameKey, Kept<Arc<RenderImage>>>,
    /// Oldest first.
    order: VecDeque<FrameKey>,
    queue: Vec<FrameKey>,
    running: usize,
    /// Media whose frames wait to be made, one after another.
    unmade: VecDeque<SharedString>,
    is_making: bool,
    /// Media whose frames were made or can't be.
    tried: HashSet<SharedString>,
    peaks: HashMap<SharedString, Kept<Peaks>>,
    cards: HashMap<SharedString, Kept<Card>>,
}

impl Pictures {
    pub fn new(
        artwork: Arc<dyn Artwork>,
        session: &Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(session, |this, session, _: &Switched, cx| {
            this.switch(cx);
            this.list(&session, cx);
        })
        .detach();
        cx.subscribe(session, |this, session, _: &Edited, cx| {
            this.list(&session, cx);
        })
        .detach();
        Self {
            artwork,
            listed: HashSet::new(),
            frames: HashMap::new(),
            order: VecDeque::new(),
            queue: Vec::new(),
            running: 0,
            unmade: VecDeque::new(),
            is_making: false,
            tried: HashSet::new(),
            peaks: HashMap::new(),
            cards: HashMap::new(),
        }
    }

    pub fn artwork(&self) -> Arc<dyn Artwork> {
        self.artwork.clone()
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.running > 0
            || self.is_making
            || self.peaks.values().any(Kept::is_wanted)
            || self.cards.values().any(Kept::is_wanted)
    }

    fn list(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        let session = session.read(cx);
        let project = session.open().map(|open| &open.snapshot.project);
        let media = project.into_iter().flat_map(|project| &project.media);
        self.listed
            .extend(media.map(|media| SharedString::from(media.id.to_string())));
        cx.notify();
    }

    fn switch(&mut self, cx: &mut Context<Self>) {
        self.listed.clear();
        let images = self.frames.drain();
        for image in images.filter_map(|(_, kept)| kept.into_value()) {
            cx.drop_image(image, None);
        }
        self.order.clear();
        self.queue.clear();
        self.unmade.clear();
        self.tried.clear();
        self.peaks.clear();
        for card in self.cards.drain().filter_map(|(_, kept)| kept.into_value()) {
            if let Some(image) = card.picture {
                cx.drop_image(image, None);
            }
        }
    }

    /// Nobody can make a picture of it: the file is gone or can't be read.
    pub fn has_no_poster(&self, media: &str) -> bool {
        let key = FrameKey::poster(media);
        matches!(self.frames.get(&key), Some(Kept::Missing))
    }

    /// The picture that stands for a media.
    pub fn poster(&mut self, media: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        self.get(FrameKey::poster(media), cx)
    }

    /// Of a media of any project, by its id in the list of recent media.
    pub fn recent(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        self.get(FrameKey::recent(id), cx)
    }

    /// Of a second of a clip that the search in the footage found.
    pub fn moment(
        &mut self,
        fingerprint: &str,
        second: u32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        self.get(FrameKey::moment(fingerprint, second), cx)
    }

    /// The picture if it is here. If not it is fetched, and this entity tells when it came.
    pub fn frame(
        &mut self,
        media: &str,
        seconds: f64,
        height: u32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        self.get(FrameKey::new(media, seconds, height), cx)
    }

    fn get(&mut self, key: FrameKey, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        if let Some(kept) = self.frames.get(&key) {
            return kept.get();
        }
        if matches!(key.of, Of::Media) && !self.listed.contains(&key.media) {
            return None;
        }
        self.frames.insert(key.clone(), Kept::Wanted);
        self.queue.push(key);
        self.work(cx);
        None
    }

    fn work(&mut self, cx: &mut Context<Self>) {
        while self.running < WORKERS {
            let Some(key) = self.queue.pop() else { return };
            self.running += 1;
            let artwork = self.artwork.clone();
            let wanted = key.clone();
            let fetched = cx.background_spawn(async move { wanted.fetch(&*artwork) });
            cx.spawn(async move |this, cx| {
                let image = fetched.await;
                this.update(cx, |this, cx| {
                    this.running -= 1;
                    this.keep(key, image, cx);
                    this.work(cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    fn keep(&mut self, key: FrameKey, image: Kept<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if matches!(image, Kept::Meanwhile(_)) && self.tried.insert(key.media.clone()) {
            self.unmade.push_back(key.media.clone());
            self.make(cx);
        }
        self.frames.insert(key.clone(), image);
        self.order.push_back(key);
        while self.order.len() > MOST_FRAMES {
            let oldest = self
                .order
                .pop_front()
                .and_then(|key| self.frames.remove(&key));
            if let Some(image) = oldest.and_then(Kept::into_value) {
                cx.drop_image(image, None);
            }
        }
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        if self.is_making {
            return;
        }
        let Some(media) = self.unmade.pop_front() else {
            return;
        };
        self.is_making = true;
        let (artwork, wanted) = (self.artwork.clone(), media.clone());
        let made = cx.background_spawn(async move { artwork.make_frames(&wanted) });
        cx.spawn(async move |this, cx| {
            let is_made = made.await;
            this.update(cx, |this, cx| {
                this.is_making = false;
                if is_made {
                    this.ask_again(&media, cx);
                }
                this.make(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Forgets the pictures that stood in for the frames of a media.
    fn ask_again(&mut self, media: &SharedString, cx: &mut Context<Self>) {
        let stands_in = |key: &FrameKey, kept: &mut Kept<_>| {
            key.media == *media && matches!(kept, Kept::Meanwhile(_))
        };
        let gone: Vec<_> = self.frames.extract_if(stands_in).collect();
        self.order.retain(|key| self.frames.contains_key(key));
        for image in gone.into_iter().filter_map(|(_, kept)| kept.into_value()) {
            cx.drop_image(image, None);
        }
        cx.notify();
    }

    pub fn peaks(&mut self, media: &str, cx: &mut Context<Self>) -> Option<Peaks> {
        let media = SharedString::from(media.to_string());
        if let Some(kept) = self.peaks.get(&media) {
            return kept.get();
        }
        if !self.listed.contains(&media) {
            return None;
        }
        self.peaks.insert(media.clone(), Kept::Wanted);
        let (artwork, wanted) = (self.artwork.clone(), media.clone());
        let fetched = cx.background_spawn(async move { artwork.peaks(&wanted) });
        cx.spawn(async move |this, cx| {
            let peaks = fetched.await;
            this.update(cx, |this, cx| {
                this.peaks.insert(media, Kept::of(peaks));
                cx.notify();
            })
            .ok();
        })
        .detach();
        None
    }

    pub fn card(&mut self, dir: &str, height: u32, cx: &mut Context<Self>) -> Option<Card> {
        let dir = SharedString::from(dir.to_string());
        if let Some(kept) = self.cards.get(&dir) {
            return kept.get();
        }
        self.cards.insert(dir.clone(), Kept::Wanted);
        let (artwork, wanted) = (self.artwork.clone(), dir.clone());
        let fetched = cx.background_spawn(async move {
            let ProjectCard {
                seconds,
                picture: pixels,
            } = artwork.project(&wanted, height)?;
            Some(Card {
                seconds,
                picture: pixels.and_then(picture),
            })
        });
        cx.spawn(async move |this, cx| {
            let card = fetched.await;
            this.update(cx, |this, cx| {
                this.cards.insert(dir, Kept::of(card));
                cx.notify();
            })
            .ok();
        })
        .detach();
        None
    }
}

/// GPUI wants blue first.
pub fn picture(pixels: Pixels) -> Option<Arc<RenderImage>> {
    let mut bytes = Arc::unwrap_or_clone(pixels.bytes);
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = RgbaImage::from_raw(pixels.width, pixels.height, bytes)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(image)])))
}
