use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{Frame, Id, Item, ItemType, Op, Project, TrackKind};

use super::Plan;
use super::desk::{Desk, Spot};
use super::fields::move_to;
use super::footage::Footage;
use super::room::{Busy, is_free};
use super::sound_tracks::{hold_sound_tracks, why_it_stayed};
use crate::arrange::{Taken, move_away, named_item};
use crate::edit::apply_unchecked;

/// What stands over the footage and doesn't go along with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftBehind {
    /// A sentence for each track of sounds that would have landed on others.
    pub sound_tracks: Vec<String>,
    pub locked: usize,
    /// Over a clip that was deleted.
    pub over_deleted: Vec<Id>,
    /// How many clips were deleted.
    pub deleted: usize,
    pub without_room: usize,
}

impl LeftBehind {
    /// "The voice-over stayed where it was: it would have overlapped. 2 items over the deleted clip
    /// stayed."
    pub fn sentence(&self) -> Option<String> {
        let items = |count: usize| match count {
            1 => "1 item".to_owned(),
            count => format!("{count} items"),
        };
        let mut sentences = self.sound_tracks.clone();
        if !self.over_deleted.is_empty() {
            let clips = if self.deleted == 1 { "clip" } else { "clips" };
            let items = items(self.over_deleted.len());
            sentences.push(format!("{items} over the deleted {clips} stayed."));
        }
        if self.locked > 0 {
            let items = if self.locked == 1 { "item" } else { "items" };
            sentences.push(format!("{} locked {items} stayed.", self.locked));
        }
        if self.without_room > 0 {
            sentences.push(format!(
                "{} stayed: there was no room.",
                items(self.without_room)
            ));
        }
        (!sentences.is_empty()).then(|| sentences.join(" "))
    }
}

/// An edit with the moves of what follows its footage.
#[derive(Clone, Debug, PartialEq)]
pub struct Followed {
    pub plan: Plan,
    pub left: LeftBehind,
}

pub(super) struct OverlayMove {
    pub item: Id,
    pub from: Frame,
    pub to: Frame,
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
    /// What is linked to a main clip and what is locked stay, and so does a sound track whose sounds
    /// would land on others. Captions go along with any edit, so they aren't in the plan.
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
        let mut over_deleted = Vec::new();
        let mut locked = Vec::new();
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
                if !footage.is_join(spot.start) {
                    over_deleted.push(spot);
                }
                continue;
            };
            let to = (spot.start + led_to - lead).max(0.0);
            if to == spot.start {
                continue;
            }
            if spot.is_locked() {
                locked.push(spot);
                continue;
            }
            moves.push(OverlayMove {
                item: spot.item.id.clone(),
                from: spot.start,
                to,
            });
        }
        let stay = hold_sound_tracks(self, &after, &touched, &mut moves);
        for spots in [&mut locked, &mut over_deleted] {
            spots.retain(|spot| !stay.contains(&spot.track.id));
        }
        let over_deleted = over_deleted.iter().map(|spot| spot.item.id.clone());
        let tracks = after.project().tracks.iter();
        let left = LeftBehind {
            sound_tracks: tracks
                .filter(|track| stay.contains(&track.id))
                .map(|track| why_it_stayed(after.project(), track))
                .collect(),
            locked: locked.len(),
            over_deleted: over_deleted.collect(),
            deleted: footage.deleted(),
            without_room: 0,
        };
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
