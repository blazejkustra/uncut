//! What every picture of the video is composed of: the drawings, and the frames of the footage.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use uncut_core::Timeline;
use uncut_core::vision::Need;
use uncut_media::{
    Cancel, Decoders, Frame, FrameSource, LaneOptions, MediaAddress, MediaError, MediaTime,
    first_able,
};
use uncut_model::{Id, Media};
use uncut_render::{FramePlan, FrameSet};
use uncut_scene::{Fonts, Shutter};

use super::scripts::{Drawn, Scripts};
use super::times::Times;
use crate::drawings::Drawings;
use crate::files::Files;
use crate::graphics::{Blur, Inserts, Trouble, ended, sentence_of, wait_for};
use crate::plan::Wanted;
use crate::player::cast::{Part, on_screen};
use crate::seen::Unseen;
use crate::{EngineError, MediaLibrary, Performance, Planner, Platform};

/// Frames kept ready of a clip that shows, and of one that comes.
const AHEAD: usize = 6;
const AHEAD_OF_CUT: usize = 2;
/// How long before it shows a clip is opened, in seconds.
const OPEN_BEFORE: f64 = 1.0;
/// How long a frame may take. Then the export gives up.
const DECODE_LIMIT: Duration = Duration::from_secs(60);
/// The most sub-frames of motion blur, with a GPU and without.
const FINEST: u16 = 32;
const FINEST_IN_SOFTWARE: u16 = 4;

pub(super) struct Pictures<'a> {
    timeline: Arc<Timeline>,
    library: &'a dyn MediaLibrary,
    files: Arc<Files>,
    decoders: Arc<dyn Decoders>,
    planner: Planner,
    scripts: Scripts,
    inserts: Inserts,
    times: Times,
    texts: Arc<HashMap<Id, Arc<str>>>,
    /// The first one comes last.
    coming: Vec<Entrance>,
    lanes: HashMap<Id, Lane>,
    /// Items that aren't drawn, and have been said to be.
    left_out: HashSet<Id>,
    pub warnings: Vec<String>,
}

/// An item, and the frames it shows.
struct Entrance {
    item: Id,
    from: f64,
    to: f64,
}

struct Lane {
    source: Box<dyn FrameSource>,
    until: f64,
    is_on_screen: bool,
}

impl<'a> Pictures<'a> {
    /// `blur` is the number of sub-frames and the shutter in degrees.
    pub fn new(
        platform: &Platform,
        timeline: &Arc<Timeline>,
        library: &'a Arc<dyn MediaLibrary>,
        files: &Arc<Files>,
        times: Times,
        blur: Option<(u16, f64)>,
        cancel: &Cancel,
    ) -> Result<Self, EngineError> {
        let mut drawings = Drawings::default();
        drawings.read(&timeline.project().media, library.as_ref());
        let fonts = Fonts::load(&library.brand_fonts());
        let decoders = first_able(platform.decoders.clone());
        let blur = blur.map(|(samples, degrees)| Blur {
            shutter: Shutter::of(Some(samples.into()), Some(degrees)),
            most: if platform.gpu.is_software() {
                FINEST_IN_SOFTWARE
            } else {
                FINEST
            },
        });
        let everything = timeline.items_in(0.0..f64::INFINITY);
        let coming = everything.into_iter().rev().map(|playing| Entrance {
            item: playing.item.id.clone(),
            from: playing.frames.start,
            to: playing.frames.end,
        });
        Ok(Self {
            scripts: Scripts::new(timeline, times, library, &fonts, blur, cancel)?,
            inserts: Inserts::new(
                Arc::clone(library),
                Arc::clone(files),
                Arc::clone(&decoders),
                None,
                DECODE_LIMIT,
            ),
            timeline: Arc::clone(timeline),
            library: library.as_ref(),
            files: Arc::clone(files),
            decoders,
            planner: Planner::new(fonts).seeing(Arc::clone(library)),
            times,
            texts: drawings.by_media(),
            coming: coming.collect(),
            lanes: HashMap::new(),
            left_out: HashSet::new(),
            warnings: Vec::new(),
        })
    }

    /// Pictures are asked for in order.
    pub fn at(
        &mut self,
        picture: u64,
        cancel: &Cancel,
    ) -> Result<(FramePlan, FrameSet), EngineError> {
        let frame = self.times.frame_of(picture);
        self.lanes.retain(|_, lane| lane.until > frame);
        self.open_coming(frame)?;
        let texts = Arc::clone(&self.texts);
        let markup = |media: &Media| texts.get(&media.id).cloned();
        let mut drawn = self.scripts.of(picture, cancel)?;
        self.warn_of_missing(&drawn);
        let project = self.timeline.project();
        let planned = self
            .planner
            .plan_with(&self.timeline, frame, &markup, &mut |visual| {
                let known = drawn
                    .iter()
                    .position(|(cue, _)| cue.item.id == visual.item.id);
                match known.map(|known| drawn.swap_remove(known)) {
                    Some((_, Ok(lists))) => Performance::Drawn(lists),
                    Some((cue, Err(trouble @ Trouble::Failed { .. }))) => {
                        Performance::Failed(sentence_of(project, &cue, &trouble), Vec::new())
                    }
                    Some((_, Err(Trouble::Unreadable(_)))) | None => Performance::Nothing,
                }
            });
        if let Some((item, message)) = planned.problems.into_iter().next() {
            return Err(EngineError::Graphic { item, message });
        }
        self.check_seen(&planned.unseen)?;
        let mut frames = FrameSet::default();
        for wanted in planned.pictures {
            if let Some(picture) = self.decode(&wanted, frame, cancel)? {
                frames.0.push((wanted.layer, picture));
            }
        }
        self.inserts.fill(
            self.timeline.project(),
            &planned.inserts,
            &mut frames,
            cancel,
        )?;
        Ok((planned.plan, frames))
    }

    /// A face that should be blurred mustn't show. A background that stays is only told about.
    fn check_seen(&mut self, unseen: &[Unseen]) -> Result<(), EngineError> {
        for Unseen { item, needs } in unseen {
            let name = self.name_of(item);
            if *needs == Need::Faces {
                return Err(EngineError::Refused(format!(
                    "The faces in {name} couldn't be found, so they can't be blurred. Turn the \
                     face blur off to export without it."
                )));
            }
            if self.left_out.insert(item.clone()) {
                self.warnings.push(format!(
                    "The background of {name} couldn't be removed, so it shows."
                ));
            }
        }
        Ok(())
    }

    /// A graphic whose file can't be read is left out, and the video is made without it. `Edit` names
    /// those of the ended format.
    fn warn_of_missing(&mut self, drawn: &Drawn) {
        for (cue, lists) in drawn {
            let Err(trouble @ Trouble::Unreadable(_)) = lists else {
                continue;
            };
            if ended(&cue.item).is_none() && self.left_out.insert(cue.item.id.clone()) {
                let source = cue.item.src.as_deref().unwrap_or_default();
                self.warnings.push(format!(
                    "{}: {source} isn't drawn: {trouble}.",
                    self.name_of(&cue.item.id)
                ));
            }
        }
    }

    fn open_coming(&mut self, frame: f64) -> Result<(), EngineError> {
        let soon = frame + OPEN_BEFORE * self.timeline.project().canvas.fps;
        while let Some(next) = self.coming.pop_if(|next| next.from <= soon) {
            let first = next.from.max(frame).ceil();
            let parts = on_screen(&self.timeline, first);
            if let Some(part) = parts.into_iter().find(|part| part.item == next.item) {
                self.open(&part, next.to)?;
            }
        }
        Ok(())
    }

    /// Nothing for a clip that plays backwards from a copy that isn't there.
    fn open(&mut self, part: &Part, until: f64) -> Result<(), EngineError> {
        let Some(address) = self.address_of(part)? else {
            if self.left_out.insert(part.item.clone()) {
                self.warnings.push(format!(
                    "{} plays backwards from a reversed copy that couldn't be made, so it isn't \
                     drawn.",
                    self.name_of(&part.item)
                ));
            }
            return Ok(());
        };
        let options = LaneOptions {
            first: MediaTime::from_seconds(part.seconds),
            ahead: AHEAD_OF_CUT,
            size: None,
            wake: None,
        };
        let opened = self
            .files
            .open(&address)
            .and_then(|file| self.decoders.open(&file, options));
        let lane = Lane {
            source: opened.map_err(|error| failed(&part.media, error))?,
            until,
            is_on_screen: false,
        };
        self.lanes.insert(part.item.clone(), lane);
        Ok(())
    }

    fn address_of(&self, part: &Part) -> Result<Option<MediaAddress>, EngineError> {
        if let Some(reversed) = part.reversed {
            return Ok(self.library.reversed(&part.media, reversed));
        }
        let address = self.library.original(&part.media);
        address.map(Some).ok_or_else(|| {
            let error = MediaError::NotFound("its file isn't known".into());
            failed(&part.media, error)
        })
    }

    fn name_of(&self, item: &Id) -> String {
        let tracks = self.timeline.project().tracks.iter();
        let mut items = tracks.flat_map(|track| &track.items);
        let known = items.find(|known| known.id == *item);
        let name = known.and_then(|known| known.name.clone());
        format!("\"{}\"", name.unwrap_or_else(|| item.clone()))
    }

    fn decode(
        &mut self,
        wanted: &Wanted,
        frame: f64,
        cancel: &Cancel,
    ) -> Result<Option<Arc<Frame>>, EngineError> {
        let item = &wanted.layer.item;
        if !self.lanes.contains_key(item) && !self.left_out.contains(item) {
            let parts = on_screen(&self.timeline, frame);
            if let Some(part) = parts.iter().find(|part| part.item == *item) {
                self.open(part, f64::INFINITY)?;
            }
        }
        let Some(lane) = self.lanes.get_mut(item) else {
            return Ok(None);
        };
        if !lane.is_on_screen {
            lane.source.set_ahead(AHEAD);
            lane.is_on_screen = true;
        }
        let at = MediaTime::from_seconds(wanted.seconds);
        let picture = wait_for(lane.source.as_ref(), at, DECODE_LIMIT, cancel);
        picture.map(Some).map_err(|error| match error {
            MediaError::Cancelled => EngineError::Cancelled,
            error => failed(&wanted.media, error),
        })
    }
}

fn failed(media: &Id, error: MediaError) -> EngineError {
    EngineError::Media {
        media: Some(media.clone()),
        error,
    }
}
