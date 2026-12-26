//! The picture the render thread is after: the frames it needs, and whether it differs from the
//! one that shows.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_media::{Frame, MediaTime, Taken};
use uncut_model::Id;
use uncut_render::{Content, FramePlan, FrameSet, Layer};

use super::link::Scene;
use super::transport::Moment;
use crate::Wanted;

/// While something is dragged, a picture that is being decoded gets this long before the newest
/// position takes over. Without it a fast drag would show nothing until it ends.
const CHASE_LIMIT: Duration = Duration::from_millis(150);
/// After this long the picture is drawn without what is missing.
const PATIENCE: Duration = Duration::from_secs(1);

/// The frame to show while nothing plays, or to begin with.
pub struct Target {
    pub frame: f64,
    pub jumps: u64,
    since: Instant,
    pub is_reached: bool,
}

impl Target {
    pub fn new() -> Self {
        Self {
            frame: 0.0,
            jumps: 0,
            since: Instant::now(),
            is_reached: true,
        }
    }

    /// Follows the moment. Returns whether the lanes have to go somewhere else.
    pub fn follow(&mut self, moment: &Moment) -> bool {
        if moment.is_moving && moment.jumps == self.jumps {
            self.frame = moment.shown;
            return false;
        }
        let is_there = self.is_of(moment);
        let is_chasing =
            moment.is_dragged && !self.is_reached && self.since.elapsed() < CHASE_LIMIT;
        if is_there || is_chasing {
            return false;
        }
        *self = Self {
            frame: moment.shown,
            jumps: moment.jumps,
            since: Instant::now(),
            is_reached: false,
        };
        true
    }

    pub fn is_of(&self, moment: &Moment) -> bool {
        moment.jumps == self.jumps && moment.shown == self.frame
    }

    /// The program changed under it.
    pub fn renew(&mut self) {
        self.since = Instant::now();
        self.is_reached = false;
    }

    pub fn has_waited_long_enough(&self) -> bool {
        self.since.elapsed() >= PATIENCE
    }
}

/// The frames that are there for a plan.
#[derive(Default)]
pub struct Gathered {
    pub frames: FrameSet,
    /// Every layer has the frame that is due, or never gets one.
    pub is_exact: bool,
    /// A layer has nothing to show at all.
    pub has_gap: bool,
    /// Items whose successor has the frame.
    pub promoted: Vec<Id>,
    /// Items whose lane failed.
    pub failed: Vec<Id>,
}

pub fn seek(scene: &Scene, wanted: &[Wanted]) {
    for picture in wanted {
        let Some(slot) = scene.lanes.get(&picture.layer.item) else {
            continue;
        };
        let at = MediaTime::from_seconds(picture.seconds);
        for lane in slot.lane.iter().chain(&slot.successor) {
            lane.seek(at);
        }
    }
}

pub fn gather(scene: &Scene, wanted: &[Wanted]) -> Gathered {
    let mut gathered = Gathered {
        is_exact: true,
        ..Gathered::default()
    };
    for picture in wanted {
        match take(scene, picture, &mut gathered) {
            Some(Taken::Exact(frame)) => gathered.add(picture, frame),
            Some(Taken::Earlier(frame)) => {
                gathered.is_exact = false;
                gathered.add(picture, frame);
            }
            Some(Taken::Nothing) => {
                gathered.is_exact = false;
                gathered.has_gap = true;
            }
            None => {}
        }
    }
    gathered
}

/// `None` for a picture that never comes.
fn take(scene: &Scene, picture: &Wanted, gathered: &mut Gathered) -> Option<Taken> {
    let item = &picture.layer.item;
    let Some(slot) = scene.lanes.get(item) else {
        return Some(Taken::Nothing);
    };
    let at = MediaTime::from_seconds(picture.seconds);
    if let Some(successor) = &slot.successor
        && let frame @ Taken::Exact(_) = successor.take(at)
    {
        gathered.promoted.push(item.clone());
        return Some(frame);
    }
    let Some(lane) = &slot.lane else {
        return (!slot.is_lost).then_some(Taken::Nothing);
    };
    let taken = lane.take(at);
    let has_failed = !matches!(taken, Taken::Exact(_)) && lane.state().error.is_some();
    if has_failed {
        gathered.failed.push(item.clone());
    }
    Some(taken)
}

impl Gathered {
    fn add(&mut self, picture: &Wanted, frame: Arc<Frame>) {
        self.frames.0.push((picture.layer.clone(), frame));
    }
}

/// Whether two pictures of the same size are the same.
pub fn is_same_picture(one: (&FramePlan, &FrameSet), other: (&FramePlan, &FrameSet)) -> bool {
    let (plan, frames) = one;
    let (other_plan, other_frames) = other;
    let has_same_frames = frames.0.len() == other_frames.0.len()
        && frames
            .0
            .iter()
            .zip(&other_frames.0)
            .all(|(one, other)| one.0 == other.0 && Arc::ptr_eq(&one.1, &other.1));
    has_same_frames
        && plan.canvas == other_plan.canvas
        && plan.background == other_plan.background
        && plan.layers.len() == other_plan.layers.len()
        && plan
            .layers
            .iter()
            .zip(&other_plan.layers)
            .all(|(one, other)| is_same_layer(one, other))
}

fn is_same_layer(one: &Layer, other: &Layer) -> bool {
    let is_still = |layer: &Layer| layer.effects.is_none() && layer.shaders.is_empty();
    one.item == other.item
        && is_same_content(&one.content, &other.content)
        && one.clip_box == other.clip_box
        && one.resting_area == other.resting_area
        && one.opacity == other.opacity
        && one.motion == other.motion
        && one.cut == other.cut
        && is_still(one)
        && is_still(other)
}

fn is_same_content(one: &Content, other: &Content) -> bool {
    match (one, other) {
        (Content::Footage, Content::Footage) => true,
        (Content::Solid(one), Content::Solid(other)) => one == other,
        (Content::Nodes(one), Content::Nodes(other)) => {
            one.len() == other.len()
                && one
                    .iter()
                    .zip(other)
                    .all(|(one, other)| one.digest == other.digest)
        }
        _ => false,
    }
}

/// Which source frames have shown, to count those that should have and didn't.
#[derive(Default)]
pub struct Ledger {
    seen: HashMap<Id, Seen>,
    /// The time between two ticks when none is missed.
    tick: Option<f64>,
}

struct Seen {
    wanted: f64,
    end: MediaTime,
}

impl Ledger {
    pub fn clear(&mut self) {
        self.seen.clear();
    }

    /// Counts the frames between those of the last tick and these that a tick should have shown.
    /// `gap` is the time since the last tick.
    pub fn note(&mut self, wanted: &[Wanted], frames: &FrameSet, gap: f64) -> u64 {
        const SHORTEST_TICK: f64 = 0.004;
        let tick = self.tick.unwrap_or(gap).min(gap.max(SHORTEST_TICK));
        self.tick = Some(tick);
        let mut skipped = 0;
        let mut seen = HashMap::with_capacity(wanted.len());
        for picture in wanted {
            let item = &picture.layer.item;
            let Some(frame) = frames.get(item, picture.layer.slot) else {
                continue;
            };
            if let Some(last) = self.seen.get(item) {
                let speed = (picture.seconds - last.wanted) / gap.max(SHORTEST_TICK);
                skipped += frames_left_out(last.end, frame, speed * tick);
            }
            let now = Seen {
                wanted: picture.seconds,
                end: frame.end,
            };
            seen.insert(item.clone(), now);
        }
        self.seen = seen;
        skipped
    }
}

/// `step` is how far the source goes on from tick to tick. Frames shorter than that can't all show.
fn frames_left_out(last_end: MediaTime, frame: &Frame, step: f64) -> u64 {
    let length = frame.end.minus(frame.start).seconds();
    let gap = frame.start.minus(last_end).seconds() - (step - length).max(0.0);
    if length <= 0.0 || gap <= 0.0 || frame.end == MediaTime::FOREVER {
        return 0;
    }
    (gap / length).round() as u64
}
