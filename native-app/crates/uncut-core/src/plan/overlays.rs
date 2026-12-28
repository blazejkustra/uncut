use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{Frame, Id, Item, ItemType, Op, Project, TrackKind};

use super::Plan;
use super::desk::{Desk, Spot};
use super::fields::move_to;
use super::footage::Footage;
use super::room::{Busy, is_free};
use crate::arrange::{Taken, move_away, named_item};
use crate::edit::apply_unchecked;

/// What stands over the footage and doesn't go along with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftBehind {
    pub locked: usize,
    /// Over a clip that was deleted.
    pub over_deleted: usize,
    pub without_room: usize,
}

impl LeftBehind {
    fn count(&self) -> usize {
        self.locked + self.over_deleted + self.without_room
    }

    /// "2 items stayed where they were: 1 is locked, 1 stood over a deleted clip."
    pub fn sentence(&self) -> Option<String> {
        let reason = |count: usize, one: &str, many: &str| {
            (count > 0).then(|| format!("{count} {}", verb(count, one, many)))
        };
        let reasons = [
            reason(self.locked, "is locked", "are locked"),
            reason(
                self.over_deleted,
                "stood over a deleted clip",
                "stood over deleted clips",
            ),
            reason(self.without_room, "had no room", "had no room"),
        ];
        let reasons: Vec<_> = reasons.into_iter().flatten().collect();
        let count = self.count();
        let stayed = verb(
            count,
            "item stayed where it was",
            "items stayed where they were",
        );
        (count > 0).then(|| format!("{count} {stayed}: {}.", reasons.join(", ")))
    }
}

fn verb<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

/// An edit with the moves of what follows its footage.
#[derive(Clone, Debug, PartialEq)]
pub struct Followed {
    pub plan: Plan,
    pub left: LeftBehind,
}

struct OverlayMove {
    item: Id,
    from: Frame,
    to: Frame,
}

impl OverlayMove {
    /// Those that go left from the first on, then those that go right from the last on, so that
    /// none is in the way of the next.
    fn sort(moves: &mut [Self]) {
        moves.sort_by(|one, other| {
            let is_right = |step: &Self| step.to > step.from;
            let order = is_right(one).cmp(&is_right(other));
            let by_start = one.from.total_cmp(&other.from);
            order.then(if is_right(one) {
                by_start.reverse()
            } else {
                by_start
            })
        });
    }
}

impl Desk {
    /// The plan with the moves that keep what lies over the footage at its moment of it, when the
    /// plan changes the times of main clips. What has no room on its track goes to another one.
    /// Captions, what is linked to a main clip and what is locked stay.
    pub fn with_overlays(&self, plan: Plan) -> Plan {
        self.following(plan).plan
    }

    /// The same, with what stays behind.
    pub fn following(&self, mut plan: Plan) -> Followed {
        let Some((after, mut moves, mut left)) = self.overlay_moves(&plan) else {
            return Followed {
                plan,
                left: LeftBehind::default(),
            };
        };
        let own = plan.ops.len();
        let in_place = moves.iter().map(|step| move_to(&step.item, None, step.to));
        plan.ops.extend(in_place);
        if self.draft(&plan.ops).is_err() {
            OverlayMove::sort(&mut moves);
            plan.ops.truncate(own);
            plan.ops.extend(self.moves_with_room(&after, &moves));
        }
        if self.draft(&plan.ops).is_err() {
            plan.ops.truncate(own);
            left.without_room = moves.len();
            moves.clear();
        }
        plan.summary = match moves.len() {
            0 => plan.summary,
            1 => format!("{} (1 overlay follows)", plan.summary),
            count => format!("{} ({count} overlays follow)", plan.summary),
        };
        Followed { plan, left }
    }

    fn overlay_moves(&self, plan: &Plan) -> Option<(Desk, Vec<OverlayMove>, LeftBehind)> {
        if plan.is_empty() {
            return None;
        }
        let after = Desk::new(self.draft(&plan.ops).ok()?);
        let footage = Footage::new(self, &after)?;
        if !footage.is_changed() {
            return None;
        }
        let touched: HashSet<_> = plan.ops.iter().filter_map(named_item).collect();
        let is_placed = |spot: &Spot| spot.is_main() || touched.contains(spot.item.id.as_str());
        let mut moves = Vec::new();
        let mut left = LeftBehind::default();
        for spot in after.spots() {
            let is_led = || after.mates(&spot.item.id).any(|mate| is_placed(&mate));
            let is_new = self.find(&spot.item.id).is_none();
            let is_captions = spot.item.item_type == ItemType::Captions;
            if is_new || is_captions || is_placed(&spot) || is_led() {
                continue;
            }
            let mates = after.mates(&spot.item.id).map(|mate| mate.start);
            let lead = mates.fold(spot.start, f64::min);
            let Some(led_to) = footage.moved(lead) else {
                left.over_deleted += usize::from(!footage.is_join(spot.start));
                continue;
            };
            let to = (spot.start + led_to - lead).max(0.0);
            if to == spot.start {
                continue;
            }
            if spot.is_locked() {
                left.locked += 1;
                continue;
            }
            moves.push(OverlayMove {
                item: spot.item.id.clone(),
                from: spot.start,
                to,
            });
        }
        Some((after, moves, left))
    }

    /// The moves one after another, each on a track that has room for it by then.
    fn moves_with_room(&self, after: &Desk, moves: &[OverlayMove]) -> Vec<Op> {
        let mut taken = Taken::new(self.project());
        taken.see(after.project());
        let mut now = Arc::clone(after.project());
        let mut ops = Vec::new();
        for step in moves {
            let step_ops = move_with_room(&now, step, &mut taken);
            let Ok(next) = apply_unchecked(&now, &step_ops) else {
                continue;
            };
            now = next;
            ops.extend(step_ops);
        }
        ops
    }
}

fn move_with_room(now: &Arc<Project>, step: &OverlayMove, taken: &mut Taken) -> Vec<Op> {
    let desk = Desk::new(Arc::clone(now));
    let Some(spot) = desk.find(&step.item) else {
        return Vec::new();
    };
    let own = Busy::new(spot.track, Some(&step.item));
    if own.is_free(step.to, spot.item.duration) {
        return vec![move_to(&step.item, None, step.to)];
    }
    let above = spot.lane.checked_sub(1).map(|lane| &now.tracks[lane]);
    let above = above.filter(|track| {
        track.kind == spot.track.kind
            && track.kind != TrackKind::Audio
            && track.locked != Some(true)
            && track.hidden == spot.track.hidden
            && is_free(track, step.to, spot.item.duration)
    });
    if let Some(track) = above {
        return vec![move_to(&step.item, Some(&track.id), step.to)];
    }
    let item = Item {
        start: Some(step.to),
        ..Item::clone(spot.item)
    };
    move_away(now, spot.lane, &item, taken)
}
