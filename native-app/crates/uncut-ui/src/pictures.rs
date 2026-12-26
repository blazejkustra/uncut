//! Pictures and peaks of the media, fetched on workers and kept while there is room.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use gpui::{AppContext as _, Context, RenderImage, SharedString};
use image::{Frame, RgbaImage};

use crate::host::{Artwork, Peaks, Pixels, ProjectCard};

const WORKERS: usize = 3;
/// About 60 MB of filmstrip.
const MOST_FRAMES: usize = 1500;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FrameKey {
    media: SharedString,
    /// Thousandths of a second.
    at: i64,
    height: u32,
}

impl FrameKey {
    fn new(media: &str, seconds: f64, height: u32) -> Self {
        Self {
            media: media.to_string().into(),
            at: (seconds * 1000.0).round() as i64,
            height,
        }
    }
}

enum Kept<T> {
    Wanted,
    Missing,
    Here(T),
}

impl<T: Clone> Kept<T> {
    fn get(&self) -> Option<T> {
        match self {
            Self::Here(value) => Some(value.clone()),
            _ => None,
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
    frames: HashMap<FrameKey, Kept<Arc<RenderImage>>>,
    /// Oldest first.
    order: VecDeque<FrameKey>,
    queue: Vec<FrameKey>,
    running: usize,
    peaks: HashMap<SharedString, Kept<Peaks>>,
    cards: HashMap<SharedString, Kept<Card>>,
}

impl Pictures {
    pub fn new(artwork: Arc<dyn Artwork>) -> Self {
        Self {
            artwork,
            frames: HashMap::new(),
            order: VecDeque::new(),
            queue: Vec::new(),
            running: 0,
            peaks: HashMap::new(),
            cards: HashMap::new(),
        }
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.running > 0
            || self.peaks.values().any(Kept::is_wanted)
            || self.cards.values().any(Kept::is_wanted)
    }

    pub fn switch(&mut self, cx: &mut Context<Self>) {
        for (_, kept) in self.frames.drain() {
            if let Kept::Here(image) = kept {
                cx.drop_image(image, None);
            }
        }
        self.order.clear();
        self.queue.clear();
        self.peaks.clear();
    }

    /// Nobody can make a picture of it: the file is gone or can't be read.
    pub fn has_no_frame(&self, media: &str, seconds: f64, height: u32) -> bool {
        let key = FrameKey::new(media, seconds, height);
        matches!(self.frames.get(&key), Some(Kept::Missing))
    }

    /// The picture if it is here. If not it is fetched, and this entity tells when it came.
    pub fn frame(
        &mut self,
        media: &str,
        seconds: f64,
        height: u32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let key = FrameKey::new(media, seconds, height);
        if let Some(kept) = self.frames.get(&key) {
            return kept.get();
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
            let fetched = cx.background_spawn(async move {
                let seconds = wanted.at as f64 / 1000.0;
                let pixels = artwork.frame(&wanted.media, seconds, wanted.height);
                pixels.and_then(picture)
            });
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

    fn keep(&mut self, key: FrameKey, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        self.frames.insert(key.clone(), Kept::of(image));
        self.order.push_back(key);
        while self.order.len() > MOST_FRAMES {
            let oldest = self
                .order
                .pop_front()
                .and_then(|key| self.frames.remove(&key));
            if let Some(Kept::Here(image)) = oldest {
                cx.drop_image(image, None);
            }
        }
    }

    pub fn peaks(&mut self, media: &str, cx: &mut Context<Self>) -> Option<Peaks> {
        let media = SharedString::from(media.to_string());
        if let Some(kept) = self.peaks.get(&media) {
            return kept.get();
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
