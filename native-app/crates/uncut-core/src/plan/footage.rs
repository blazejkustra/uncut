use rustc_hash::FxHashMap;
use uncut_compat::number::round;
use uncut_model::{Frame, Item};

use super::desk::{Desk, Spot};
use crate::arrange::has_same_ramp;

/// The main track before and after an edit.
pub(crate) struct Footage<'a> {
    before: Vec<Spot<'a>>,
    after: FxHashMap<&'a str, Spot<'a>>,
    end_before: Frame,
    end_after: Frame,
}

impl<'a> Footage<'a> {
    pub(crate) fn new(before: &'a Desk, after: &'a Desk) -> Option<Self> {
        let before: Vec<_> = before.spots_on(before.main_lane()?).collect();
        let after: Vec<_> = after.spots_on(after.main_lane()?).collect();
        let end_of = |spots: &[Spot]| spots.iter().map(Spot::end).fold(0.0, f64::max);
        Some(Self {
            end_before: end_of(&before),
            end_after: end_of(&after),
            after: after
                .into_iter()
                .map(|spot| (spot.item.id.as_str(), spot))
                .collect(),
            before,
        })
    }

    pub(super) fn is_changed(&self) -> bool {
        self.before.iter().any(|old| {
            let now = self.after.get(old.item.id.as_str());
            now.is_none_or(|now| now.start != old.start || !is_timed_alike(old.item, now.item))
        })
    }

    /// How many clips are gone.
    pub(super) fn deleted(&self) -> usize {
        let gone = |old: &&Spot| !self.after.contains_key(old.item.id.as_str());
        self.before.iter().filter(gone).count()
    }

    /// Where the footage under a frame of the timeline before plays now. After the end it's the
    /// distance from the end that stays, in a gap the one from the clip before it. None when the
    /// clip there is gone.
    pub(super) fn moved(&self, frame: Frame) -> Option<Frame> {
        let Some(old) = self.clip_at(frame) else {
            return Some(self.beside_clips(frame));
        };
        let now = self.after.get(old.item.id.as_str())?;
        let played = old.item.source_frames(frame - old.start);
        let source = old.item.in_frame.unwrap_or(0.0) + played;
        let local = now
            .item
            .local_frame(source - now.item.in_frame.unwrap_or(0.0));
        Some(now.start + round(local).max(0.0).min(now.item.duration - 1.0))
    }

    /// The clip that played at a frame before.
    pub(crate) fn clip_at(&self, frame: Frame) -> Option<Spot<'a>> {
        let next = self.next_after(frame);
        let under = next.checked_sub(1).map(|index| self.before[index]);
        under.filter(|spot| frame < spot.end())
    }

    /// The clip that plays at a frame now.
    pub(crate) fn now_at(&self, frame: Frame) -> Option<Spot<'a>> {
        let mut now = self.after.values().copied();
        now.find(|spot| (spot.start..spot.end()).contains(&frame))
    }

    /// The place in the film before of the first clip that starts after a frame.
    fn next_after(&self, frame: Frame) -> usize {
        self.before.partition_point(|spot| spot.start <= frame)
    }

    /// Where a frame that no clip played at is now.
    pub(crate) fn beside_clips(&self, frame: Frame) -> Frame {
        let by = match frame >= self.end_before {
            true => self.end_after - self.end_before,
            false => self.gap_shift(self.next_after(frame)),
        };
        frame + by
    }

    /// The frame, or where the film goes on when it's shorter now: a place for what stood on a clip
    /// that is gone.
    pub(crate) fn beside_deleted(&self, frame: Frame) -> Frame {
        let later = &self.before[self.next_after(frame)..];
        let next = later
            .iter()
            .find_map(|spot| self.after.get(spot.item.id.as_str()));
        frame.min(next.map_or(self.end_after, |next| next.start))
    }

    /// How far the gap before the clip at this place moved: with the clip before it, else with the
    /// nearest one that is still there.
    fn gap_shift(&self, next: usize) -> Frame {
        let (earlier, later) = self.before.split_at(next);
        let now_of = |old: &Spot| self.after.get(old.item.id.as_str());
        let by_end = |old: &Spot| now_of(old).map(|now| now.end() - old.end());
        let by_start = |old: &Spot| now_of(old).map(|now| now.start - old.start);
        let last = earlier.last().and_then(by_end);
        last.or_else(|| later.iter().find_map(by_start))
            .or_else(|| earlier.iter().rev().find_map(by_end))
            .unwrap_or(0.0)
    }

    /// Whether a frame is where a deleted clip started and the next one starts now.
    pub(super) fn is_join(&self, frame: Frame) -> bool {
        let mut starts = self.after.values().map(|now| now.start);
        starts.any(|start| start == frame)
    }
}

fn is_timed_alike(one: &Item, other: &Item) -> bool {
    one.duration == other.duration
        && one.speed.unwrap_or(1.0) == other.speed.unwrap_or(1.0)
        && one.in_frame.unwrap_or(0.0) == other.in_frame.unwrap_or(0.0)
        && has_same_ramp(one, other)
}
