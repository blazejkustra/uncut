use std::collections::HashSet;

use uncut_model::{Frame, Id, ItemType, Op};

use super::desk::{Desk, Spot, try_sentence};
use super::fields::{Fields, move_to};
use super::{Plan, Planned};
use crate::arrange::{refusal, with_links};
use crate::words::{item_label, seconds};

/// An empty stretch of a track, [from, to), before an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub track: Id,
    pub from: Frame,
    pub to: Frame,
    /// The item after it.
    pub next: Id,
}

impl Desk {
    /// The gaps of a track in the order of time. A captions track has none.
    pub fn gaps(&self, track: &str) -> Vec<Gap> {
        let Some(lane) = self.lane_of(track) else {
            return Vec::new();
        };
        let mut spots: Vec<_> = self.spots_on(lane).collect();
        let is_captions = |spot: &Spot| spot.item.item_type == ItemType::Captions;
        if spots.iter().any(is_captions) {
            return Vec::new();
        }
        spots.sort_by(|one, other| one.start.total_cmp(&other.start));
        let mut gaps = Vec::new();
        let mut end = 0.0;
        for spot in spots {
            if spot.start > end {
                gaps.push(Gap {
                    track: track.to_owned(),
                    from: end,
                    to: spot.start,
                    next: spot.item.id.clone(),
                });
            }
            end = f64::max(end, spot.end());
        }
        gaps
    }

    pub fn gap_at(&self, track: &str, frame: Frame) -> Option<Gap> {
        let mut gaps = self.gaps(track).into_iter();
        gaps.find(|gap| gap.from <= frame && frame < gap.to)
    }

    /// The gap right before an item of a track.
    pub fn gap_before(&self, track: &str, next: &str) -> Option<Gap> {
        self.gaps(track).into_iter().find(|gap| gap.next == next)
    }

    /// Closes the gap before an item: what is after it on its track moves left, and what is linked
    /// to that along with it.
    pub fn close_gap(&self, track: &str, next: &str) -> Planned {
        let gap = self.gap_before(track, next);
        let gap = gap.ok_or("There's no gap there to close.")?;
        let found = self.track(track).ok_or("There's no gap there to close.")?;
        if found.locked == Some(true) {
            return Err(format!(
                "The {} track is locked. Unlock it to close the gap.",
                found.name
            ));
        }
        let later = self.after_gap(&gap);
        let ops = closing_ops(&gap, &later)?;
        let ops = with_links(self.project(), &ops)?;
        let after = Self::new(try_sentence(self.project(), &ops)?);
        let length = gap.to - gap.from;
        if let Some(stuck) = self.out_of_step(&after, &self.with_free_mates(&later), length) {
            let label = item_label(self.project(), &stuck);
            return Err(refusal(&format!("{label} has no room")));
        }
        let summary = format!(
            "Close the {} gap before {}",
            seconds(length, self.fps()),
            item_label(self.project(), next)
        );
        Ok(Plan::new(ops, summary))
    }

    fn after_gap(&self, gap: &Gap) -> Vec<Spot<'_>> {
        let lane = self.lane_of(&gap.track);
        let spots = lane.into_iter().flat_map(|lane| self.spots_on(lane));
        spots.filter(|spot| spot.start >= gap.to).collect()
    }

    fn with_free_mates<'a>(&'a self, spots: &[Spot<'a>]) -> HashSet<&'a str> {
        let mates = spots.iter().flat_map(|spot| self.mates(&spot.item.id));
        let mates = mates.filter(|mate| !mate.is_locked());
        let all = spots.iter().copied().chain(mates);
        all.map(|spot| spot.item.id.as_str()).collect()
    }

    /// The first item that didn't move back by `frames` with the others, or did though it stays.
    fn out_of_step(&self, after: &Self, moved: &HashSet<&str>, frames: Frame) -> Option<Id> {
        let is_off = |spot: &Spot| {
            let id = spot.item.id.as_str();
            let back = if moved.contains(id) { frames } else { 0.0 };
            let now = after.find(id);
            now.is_some_and(|now| now.start != spot.start - back)
        };
        let stuck = self.spots().find(is_off);
        stuck.map(|spot| spot.item.id.clone())
    }
}

fn closing_ops(gap: &Gap, later: &[Spot]) -> Result<Vec<Op>, String> {
    if later.iter().any(Spot::is_main) {
        return Ok(vec![Fields::new().null("gap").update(&gap.next)]);
    }
    if later.iter().any(|spot| spot.item.locked == Some(true)) {
        return Err("A locked item after the gap can't move to close it.".to_owned());
    }
    let length = gap.to - gap.from;
    let back = |spot: &Spot| move_to(&spot.item.id, None, spot.start - length);
    Ok(later.iter().map(back).collect())
}
