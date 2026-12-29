//! What the render thread has of the graphics: drawings that another thread made ahead of the
//! playhead. It takes what is there and never waits.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, unbounded};
use uncut_core::{Timeline, Visual};
use uncut_media::{Frame, MediaError};
use uncut_model::{Id, Item};
use uncut_render::{FrameSet, LayerId};
use uncut_scene::PictureRef;

use super::link::Scene;
use super::rehearsal::{Look, Rehearsal, RehearsalParts};
use crate::graphics::{Insert, Lists, is_graphic};
use crate::{EngineError, Performance, Planned};

/// Drawings that are kept, and those with frames of videos in them, which are large.
const MOST_KEPT: usize = 96;
const MOST_LARGE: usize = 24;

/// Drawings by item and whole frame of the item. Both threads keep one and put the same into it in
/// the same order, so the one that draws knows what the other one still has.
pub struct Kept<T> {
    small: VecDeque<(Id, i64, T)>,
    large: VecDeque<(Id, i64, T)>,
}

/// A graphic at a frame, ready to be shown.
#[derive(Default)]
pub struct Scenery {
    pub lists: Lists,
    pub frames: FrameSet,
}

pub type Outcome = Result<Arc<Scenery>, Failure>;

#[derive(Clone, Debug)]
pub struct Failure {
    pub message: String,
    /// There is nothing to show, not even what was drawn before.
    pub is_missing: bool,
}

pub enum News {
    Drawn {
        /// The number of the edit it was drawn for.
        edition: u64,
        item: Id,
        local: i64,
        is_large: bool,
        outcome: Outcome,
    },
    /// A file changed, so the drawings of this item are old.
    Outdated(Id),
    Still(PictureRef, Result<Arc<Frame>, MediaError>),
}

/// The render thread's end.
pub struct Drawings {
    parts: Option<RehearsalParts>,
    thread: Option<(Sender<Look>, Receiver<News>)>,
    edition: u64,
    timeline: Option<Arc<Timeline>>,
    has_graphics: bool,
    kept: Kept<Outcome>,
    /// The last good drawing of each item.
    last: HashMap<Id, Arc<Scenery>>,
    stills: Vec<(PictureRef, Result<Arc<Frame>, MediaError>)>,
    looked: Option<Seen>,
}

/// Where the other thread was told to look last.
#[derive(PartialEq)]
struct Seen {
    edition: u64,
    frame: f64,
    rate: f64,
    stills: Vec<PictureRef>,
}

/// What a plan still misses of its drawings.
#[derive(Default)]
pub struct Missing {
    pub is_exact: bool,
    pub has_gap: bool,
    pub troubles: Vec<(Id, MediaError)>,
    stills: Vec<PictureRef>,
}

/// The whole frame of its item that a graphic shows in the viewer.
pub fn whole_frame(item: &Item, local: f64) -> i64 {
    const ROUNDING: f64 = 1e-6;
    let last = (item.duration - 1.0).max(0.0);
    (local + ROUNDING).floor().clamp(0.0, last) as i64
}

impl<T> Kept<T> {
    pub fn new() -> Self {
        Self {
            small: VecDeque::new(),
            large: VecDeque::new(),
        }
    }

    /// How many of a kind there are at most.
    pub fn most(is_large: bool) -> usize {
        if is_large { MOST_LARGE } else { MOST_KEPT }
    }

    pub fn get(&self, item: &str, local: i64) -> Option<&T> {
        let mut all = self.small.iter().chain(&self.large);
        let found = all.find(|(id, at, _)| *at == local && id == item);
        found.map(|(_, _, kept)| kept)
    }

    pub fn put(&mut self, item: Id, local: i64, is_large: bool, value: T) {
        let shelf = if is_large {
            &mut self.large
        } else {
            &mut self.small
        };
        if shelf.len() >= Self::most(is_large) {
            shelf.pop_front();
        }
        shelf.push_back((item, local, value));
    }

    pub fn forget(&mut self, item: &str) {
        self.small.retain(|(id, _, _)| id != item);
        self.large.retain(|(id, _, _)| id != item);
    }

    pub fn clear(&mut self) {
        self.small.clear();
        self.large.clear();
    }
}

impl Drawings {
    pub fn new(parts: RehearsalParts) -> Self {
        Self {
            parts: Some(parts),
            thread: None,
            edition: 0,
            timeline: None,
            has_graphics: false,
            kept: Kept::new(),
            last: HashMap::new(),
            stills: Vec::new(),
            looked: None,
        }
    }

    pub fn set_timeline(&mut self, timeline: &Arc<Timeline>) {
        let known = self.timeline.as_ref();
        if known.is_some_and(|known| Arc::ptr_eq(known, timeline)) {
            return;
        }
        self.edition += 1;
        self.kept.clear();
        self.stills.clear();
        let tracks = timeline.project().tracks.iter();
        let graphics = tracks.flat_map(|track| &track.items);
        let graphics: Vec<&Id> = graphics
            .filter(|item| is_graphic(item))
            .map(|item| &item.id)
            .collect();
        self.last.retain(|item, _| graphics.contains(&item));
        self.has_graphics = !graphics.is_empty();
        self.timeline = Some(Arc::clone(timeline));
    }

    pub fn clear(&mut self) {
        self.timeline = None;
        self.edition += 1;
        self.has_graphics = false;
        self.kept.clear();
        self.last.clear();
        self.stills.clear();
        self.looked = None;
    }

    /// Takes what the other thread has finished.
    pub fn catch_up(&mut self) {
        let Some((_, news)) = &self.thread else {
            return;
        };
        for one in news.try_iter() {
            match one {
                News::Drawn {
                    edition,
                    item,
                    local,
                    is_large,
                    outcome,
                } if edition == self.edition => self.kept.put(item, local, is_large, outcome),
                News::Drawn { .. } => {}
                News::Outdated(item) => self.kept.forget(&item),
                News::Still(picture, frame) => self.stills.push((picture, frame)),
            }
        }
    }

    pub fn perform(&mut self, visual: &Visual) -> Performance {
        let item = &visual.item;
        let local = whole_frame(item, visual.local);
        let last = self.last.get(&item.id);
        let stand_in = || last.map(|last| last.lists.clone()).unwrap_or_default();
        match self.kept.get(&item.id, local) {
            Some(Ok(scenery)) => {
                self.last.insert(item.id.clone(), Arc::clone(scenery));
                Performance::Drawn(scenery.lists.clone())
            }
            Some(Err(failure)) if failure.is_missing => {
                Performance::Failed(failure.message.clone(), Lists::new())
            }
            Some(Err(failure)) => Performance::Failed(failure.message.clone(), stand_in()),
            None => Performance::Late(stand_in()),
        }
    }

    /// Adds the frames inside the drawings.
    pub fn fill(&self, planned: &Planned, frames: &mut FrameSet) -> Missing {
        let mut missing = Missing {
            is_exact: planned.late.is_empty(),
            has_gap: planned.late.iter().any(|late| !late.has_stand_in),
            ..Missing::default()
        };
        for insert in &planned.inserts {
            if let Some(frame) = self.own_frame(&insert.layer) {
                frames.0.push((insert.layer.clone(), frame));
                continue;
            }
            match self.still(insert) {
                Some(Ok(frame)) => frames.0.push((insert.layer.clone(), Arc::clone(frame))),
                Some(Err(error)) => {
                    if let PictureRef::Media { id, .. } = &insert.picture {
                        missing.troubles.push((id.clone(), error.clone()));
                    }
                }
                None => {
                    missing.is_exact = false;
                    missing.has_gap = true;
                    missing.stills.push(insert.picture.clone());
                }
            }
        }
        missing
    }

    fn own_frame(&self, layer: &LayerId) -> Option<Arc<Frame>> {
        let scenery = self.last.get(&layer.item)?;
        scenery.frames.get(&layer.item, layer.slot).cloned()
    }

    fn still(&self, insert: &Insert) -> Option<&Result<Arc<Frame>, MediaError>> {
        let mut stills = self.stills.iter();
        let found = stills.find(|(picture, _)| *picture == insert.picture);
        found.map(|(_, frame)| frame)
    }

    /// Tells the other thread which frame shows, so that it draws that one and those to come.
    pub fn look_at(
        &mut self,
        scene: &Arc<Scene>,
        frame: f64,
        rate: f64,
        missing: Missing,
    ) -> Result<(), EngineError> {
        if !self.has_graphics && missing.stills.is_empty() {
            return Ok(());
        }
        let seen = Seen {
            edition: self.edition,
            frame: frame.floor(),
            rate,
            stills: missing.stills,
        };
        if self.looked.as_ref() == Some(&seen) {
            return Ok(());
        }
        if let Some(parts) = self.parts.take() {
            let (looks, looked) = unbounded();
            let (tell, news) = unbounded();
            self.thread = Some((looks, news));
            Rehearsal::start(parts, looked, tell)?;
        }
        if let Some((looks, _)) = &self.thread {
            // Without the thread nothing new comes, and what is there still shows.
            let _ = looks.send(Look {
                scene: Arc::clone(scene),
                edition: seen.edition,
                frame: seen.frame,
                rate,
                stills: seen.stills.clone(),
            });
        }
        self.looked = Some(seen);
        Ok(())
    }
}
