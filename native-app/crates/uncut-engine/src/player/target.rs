//! The picture the render thread is after: the frames it needs, and whether it differs from the
//! one that shows.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_media::{Frame, MediaTime, Taken};
use uncut_model::Id;
use uncut_render::{Content, FramePlan, FrameSet, Layer};

use super::link::{Feed, Scene, Slot};
use super::transport::Moment;
use crate::Wanted;

/// While something is dragged, a picture that is being decoded gets this long before the newest
/// position takes over. Without it a fast drag would show nothing until it ends.
const CHASE_LIMIT: Duration = Duration::from_millis(150);
/// After this long a clip shows an earlier frame than the one asked for.
const PATIENCE: Duration = Duration::from_secs(1);
/// A clip without any frame would leave a black picture. By now its lane has failed or never will.
const PATIENCE_BEFORE_BLACK: Duration = Duration::from_secs(10);

/// The frame to show while nothing plays, or to begin with.
pub struct Target {
    pub frame: f64,
    pub jumps: u64,
    since: Instant,
    pub is_reached: bool,
    /// Nothing plays and nothing is dragged, so the picture has to be the originals'.
    pub stays: bool,
}

impl Target {
    pub fn new() -> Self {
        Self {
            frame: 0.0,
            jumps: 0,
            since: Instant::now(),
            is_reached: true,
            stays: true,
        }
    }

    /// Follows the moment. Returns whether the lanes have to go somewhere else.
    pub fn follow(&mut self, moment: &Moment) -> bool {
        let stays = !moment.is_moving && !moment.is_waiting && !moment.is_dragged;
        if stays && !self.stays {
            self.renew();
        }
        self.stays = stays;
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
            stays,
        };
        true
    }

    pub fn is_of(&self, moment: &Moment) -> bool {
        moment.jumps == self.jumps && moment.shown == self.frame
    }

    /// The program changed under it, or what shows it.
    pub fn renew(&mut self) {
        self.since = Instant::now();
        self.is_reached = false;
    }

    /// `has_gap` when a clip has nothing to show.
    pub fn has_waited_long_enough(&self, has_gap: bool) -> bool {
        let patience = if has_gap {
            PATIENCE_BEFORE_BLACK
        } else {
            PATIENCE
        };
        self.since.elapsed() >= patience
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
        for feed in slot.lane.iter().chain(&slot.successor) {
            feed.source.seek(at);
        }
    }
}

/// For a picture that `stays`, the frame of a proxy is as good as an earlier one.
pub fn gather(scene: &Scene, wanted: &[Wanted], stays: bool) -> Gathered {
    let mut gathered = Gathered {
        is_exact: true,
        ..Gathered::default()
    };
    for picture in wanted {
        match take(scene, picture, stays, &mut gathered) {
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
fn take(scene: &Scene, picture: &Wanted, stays: bool, gathered: &mut Gathered) -> Option<Taken> {
    let item = &picture.layer.item;
    let Some(slot) = scene.lanes.get(item) else {
        return Some(Taken::Nothing);
    };
    let at = MediaTime::from_seconds(picture.seconds);
    if let Some(successor) = &slot.successor
        && let frame @ Taken::Exact(_) = taken_from(successor, slot, at, stays)
    {
        gathered.promoted.push(item.clone());
        return Some(frame);
    }
    let Some(lane) = &slot.lane else {
        return (!slot.is_lost).then_some(Taken::Nothing);
    };
    let taken = taken_from(lane, slot, at, stays);
    let has_failed = !matches!(taken, Taken::Exact(_)) && lane.source.state().error.is_some();
    if has_failed {
        gathered.failed.push(item.clone());
    }
    Some(taken)
}

fn taken_from(feed: &Feed, slot: &Slot, at: MediaTime, stays: bool) -> Taken {
    let has_original = !slot.is_lost;
    match feed.source.take(at) {
        Taken::Exact(frame) if stays && feed.is_proxy && has_original => Taken::Earlier(frame),
        taken => taken,
    }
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
    one.item == other.item
        && is_same_content(&one.content, &other.content)
        && one.clip_box == other.clip_box
        && one.resting_area == other.resting_area
        && one.opacity == other.opacity
        && one.motion == other.motion
        && one.cut == other.cut
        && has_same_effects(one, other)
}

/// Effects may move on with time while everything else stays.
fn has_same_effects(one: &Layer, other: &Layer) -> bool {
    let is_same = match (&one.effects, &other.effects) {
        (None, None) => true,
        (Some(own), Some(theirs)) => {
            (Arc::ptr_eq(own, theirs) || own == theirs)
                && own.moment(one.local, one.seconds) == own.moment(other.local, other.seconds)
        }
        _ => false,
    };
    let has_same_matte = match (&one.matte, &other.matte) {
        (None, None) => true,
        (Some(own), Some(theirs)) => Arc::ptr_eq(own, theirs),
        _ => false,
    };
    is_same
        && has_same_matte
        && one.faces == other.faces
        && one.shaders == other.shaders
        && (one.shaders.is_empty() || one.seconds == other.seconds)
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
    /// Frames that couldn't show, because more of them come than ticks, and haven't been missing.
    owed: f64,
}

impl Ledger {
    pub fn clear(&mut self) {
        self.seen.clear();
    }

    /// Counts the frames between those of the last tick and these that a tick should have shown.
    /// `gap` is the time since the last tick.
    pub fn note(&mut self, wanted: &[Wanted], frames: &FrameSet, gap: f64) -> u64 {
        const SHORTEST_TICK: f64 = 0.004;
        let gap = gap.max(SHORTEST_TICK);
        let tick = self.tick.unwrap_or(gap).min(gap);
        self.tick = Some(tick);
        let mut skipped = 0;
        let mut seen = HashMap::with_capacity(wanted.len());
        for picture in wanted {
            let item = &picture.layer.item;
            let Some(frame) = frames.get(item, picture.layer.slot) else {
                continue;
            };
            let mut now = Seen {
                wanted: picture.seconds,
                end: frame.end,
                owed: 0.0,
            };
            if let Some(last) = self.seen.get(item) {
                let step = (picture.seconds - last.wanted) / gap * tick;
                let (left_out, owed) = frames_left_out(last, frame.start, frame.end, step);
                skipped += left_out;
                now.owed = owed;
            }
            seen.insert(item.clone(), now);
        }
        self.seen = seen;
        skipped
    }
}

/// `step` is how far the source goes on from tick to tick. Returns also what is owed from now on.
fn frames_left_out(last: &Seen, start: MediaTime, end: MediaTime, step: f64) -> (u64, f64) {
    let length = end.minus(start).seconds();
    if length <= 0.0 || end == MediaTime::FOREVER {
        return (0, 0.0);
    }
    let missing = (start.minus(last.end).seconds() / length).round().max(0.0);
    let owed = last.owed + (step / length - 1.0).max(0.0);
    // A frame may be owed only through rounding.
    const NEXT_TO_NOTHING: f64 = 0.01;
    let settled = (owed - NEXT_TO_NOTHING).ceil().max(0.0).min(missing);
    ((missing - settled) as u64, owed - settled)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays frames of `rate` a second at these ticks, `speed` times as fast.
    fn left_out(rate: u32, speed: f64, ticks: impl Iterator<Item = u32>) -> u64 {
        let mut seen = None;
        let mut left_out = 0;
        for tick in ticks {
            let at = (f64::from(tick) + 0.3) / 60.0 * speed;
            let number = (at * f64::from(rate)).floor() as i64;
            let (start, end) = (
                MediaTime::new(number, rate),
                MediaTime::new(number + 1, rate),
            );
            let mut owed = 0.0;
            if let Some(last) = &seen {
                let (more, rest) = frames_left_out(last, start, end, speed / 60.0);
                left_out += more;
                owed = rest;
            }
            seen = Some(Seen {
                wanted: at,
                end,
                owed,
            });
        }
        left_out
    }

    #[test]
    fn only_frames_a_tick_could_have_shown_count_as_left_out() {
        assert_eq!(left_out(30, 1.0, 0..600), 0);
        assert_eq!(left_out(60, 1.0, 0..600), 0);
        assert_eq!(left_out(60, 1.5, 0..600), 0);
        assert_eq!(left_out(24, 8.0, 0..600), 0);
        let without_five = (0..600).filter(|tick| !(100..105).contains(tick));
        assert_eq!(left_out(60, 1.0, without_five), 5);
    }
}
