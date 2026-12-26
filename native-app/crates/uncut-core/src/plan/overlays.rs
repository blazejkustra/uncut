use std::collections::HashSet;

use rustc_hash::FxHashMap;
use uncut_compat::number::round;
use uncut_model::{Frame, Item, ItemType, Op};

use super::Plan;
use super::desk::{Desk, Spot};
use super::fields::move_to;
use crate::arrange::{has_same_ramp, named_item};
use crate::links::Links;

/// The main track before and after an edit.
struct Footage<'a> {
    before: Vec<Spot<'a>>,
    after: FxHashMap<&'a str, Spot<'a>>,
    end_before: Frame,
    end_after: Frame,
}

impl<'a> Footage<'a> {
    fn new(before: &'a Desk, after: &'a Desk) -> Option<Self> {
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

    fn is_changed(&self) -> bool {
        self.before.iter().any(|old| {
            let now = self.after.get(old.item.id.as_str());
            now.is_none_or(|now| now.start != old.start || !is_timed_alike(old.item, now.item))
        })
    }

    /// Where the footage under a frame of the timeline before plays now. After the end it's the
    /// distance from the end that stays.
    fn moved(&self, frame: Frame) -> Frame {
        let after = self.before.partition_point(|spot| spot.start <= frame);
        let under = after.checked_sub(1).map(|index| &self.before[index]);
        let Some(old) = under.filter(|spot| frame < spot.end()) else {
            let is_past = frame >= self.end_before;
            let by = self.end_after - self.end_before;
            return if is_past { frame + by } else { frame };
        };
        let Some(now) = self.after.get(old.item.id.as_str()) else {
            return frame;
        };
        let played = old.item.source_frames(frame - old.start);
        let source = old.item.in_frame.unwrap_or(0.0) + played;
        let local = now
            .item
            .local_frame(source - now.item.in_frame.unwrap_or(0.0));
        now.start + round(local).max(0.0).min(now.item.duration - 1.0)
    }
}

fn is_timed_alike(one: &Item, other: &Item) -> bool {
    one.duration == other.duration
        && one.speed.unwrap_or(1.0) == other.speed.unwrap_or(1.0)
        && one.in_frame.unwrap_or(0.0) == other.in_frame.unwrap_or(0.0)
        && has_same_ramp(one, other)
}

impl Desk {
    /// The plan with the moves that keep what lies over the footage at its moment of it, when the
    /// plan changes the times of main clips. Captions, linked and locked items stay. Without room
    /// for all of them the plan is left as it was.
    pub fn with_overlays(&self, mut plan: Plan) -> Plan {
        let moves = self.overlay_moves(&plan).unwrap_or_default();
        if moves.is_empty() {
            return plan;
        }
        let count = moves.len();
        let own = plan.ops.len();
        plan.ops.extend(moves);
        if self.draft(&plan.ops).is_err() {
            plan.ops.truncate(own);
            return plan;
        }
        let what = if count == 1 {
            "1 overlay follows".to_owned()
        } else {
            format!("{count} overlays follow")
        };
        plan.summary = format!("{} ({what})", plan.summary);
        plan
    }

    fn overlay_moves(&self, plan: &Plan) -> Option<Vec<Op>> {
        if plan.is_empty() {
            return None;
        }
        let after = Desk::new(self.draft(&plan.ops).ok()?);
        let footage = Footage::new(self, &after)?;
        if !footage.is_changed() {
            return None;
        }
        let links = Links::new(&after.project().tracks);
        let touched: HashSet<_> = plan.ops.iter().filter_map(named_item).collect();
        let stays = |spot: &Spot| {
            spot.is_main()
                || spot.is_locked()
                || spot.item.item_type == ItemType::Captions
                || touched.contains(spot.item.id.as_str())
                || links.member_id(&spot.item.id).is_some()
        };
        let moves = after
            .spots()
            .filter(|spot| !stays(spot))
            .filter_map(|spot| {
                let to = footage.moved(spot.start).max(0.0);
                (to != spot.start).then(|| move_to(&spot.item.id, None, to))
            });
        Some(moves.collect())
    }
}
