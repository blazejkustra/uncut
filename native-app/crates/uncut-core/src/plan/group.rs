use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use uncut_compat::number::round;
use uncut_model::timeline::fits_track;
use uncut_model::{Edge, Frame, Id, ItemType, Op, Project};

use super::desk::{Desk, Spot};
use super::fields::{Fields, move_to};
use super::room::{Busy, span_of};
use super::shift::misfit;
use super::snap::{Snap, nearest};
use super::trim::Trim;
use super::{Plan, Planned, locked_track};
use crate::arrange::{group_around, shift_main_items};

/// A move of several items by the same frames and lanes.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupMove {
    pub plan: Plan,
    /// The frames they move by.
    pub shift: Frame,
    /// The frame one of their edges stuck to.
    pub snap_at: Option<Frame>,
}

/// How far a selection is dragged.
#[derive(Clone, Copy, Debug)]
pub struct Drag<'a> {
    pub frames: Frame,
    /// Lanes down, in the order of `lanes`.
    pub lanes_down: isize,
    /// The ids of the tracks as the timeline shows them, from the top.
    pub lanes: &'a [Id],
}

impl Drag<'_> {
    /// The lane an item from `track` is over. None beside the timeline.
    fn lane_over(&self, track: &str) -> Option<&str> {
        let from = self.lanes.iter().position(|lane| lane == track)?;
        let over = from.checked_add_signed(self.lanes_down)?;
        self.lanes.get(over).map(String::as_str)
    }
}

/// Where moved items land on one track.
struct Landing {
    others: Busy,
    /// Of the moved items so far, in time order. None of them meet.
    taken: Vec<(Frame, Frame)>,
}

impl Landing {
    fn new(after: &Project, track: &str, moving: &HashSet<&str>) -> Self {
        let track = after.tracks.iter().find(|other| other.id == track);
        let items = track.into_iter().flat_map(|track| &track.items);
        let others = items.filter(|item| !moving.contains(item.id.as_str()));
        Self {
            others: Busy::of(others.map(|item| span_of(item))),
            taken: Vec::new(),
        }
    }

    /// Takes a stretch when nothing is there.
    fn take(&mut self, start: Frame, duration: Frame) -> bool {
        let end = start + duration;
        let place = self.taken.partition_point(|(other, _)| *other < end);
        let before = place.checked_sub(1).map(|before| self.taken[before]);
        let is_free = before.is_none_or(|(_, before_end)| before_end <= start)
            && self.others.is_free(start, duration);
        if is_free {
            self.taken.insert(place, (start, end));
        }
        is_free
    }
}

impl Desk {
    /// These items, and every other one that shares a group with one of them.
    pub fn with_groups(&self, items: &[Id]) -> Vec<Id> {
        let group_of = |id: &Id| self.find(id)?.item.group.as_deref();
        let groups: HashSet<_> = items.iter().filter_map(group_of).collect();
        let groups: HashSet<_> = groups.into_iter().filter(|name| !name.is_empty()).collect();
        let mut all = items.to_vec();
        if groups.is_empty() {
            return all;
        }
        let given: HashSet<_> = items.iter().collect();
        let is_grouped = |spot: &Spot| {
            let group = spot.item.group.as_deref();
            group.is_some_and(|group| groups.contains(group)) && !given.contains(&spot.item.id)
        };
        let others = self.spots().filter(is_grouped);
        all.extend(others.map(|spot| spot.item.id.clone()));
        all
    }

    /// The item and those linked to it, which a click selects together.
    pub fn with_mates(&self, item: &str) -> Vec<Id> {
        let mates = self.mates(item).map(|mate| mate.item.id.clone());
        [item.to_owned()].into_iter().chain(mates).collect()
    }

    /// These items, and those linked to them that aren't locked.
    pub fn with_unlocked_mates(&self, items: &[Id]) -> Vec<Id> {
        let mates = items.iter().flat_map(|item| self.mates(item));
        let mates = mates.filter(|mate| !mate.is_locked() && !items.contains(&mate.item.id));
        let mates: BTreeSet<_> = mates.map(|mate| mate.item.id.clone()).collect();
        items.iter().cloned().chain(mates).collect()
    }

    /// Whether a selection is one item and exactly those linked to it, and shown as that item.
    pub fn is_link_selection(&self, items: &[Id]) -> bool {
        if items.len() < 2 {
            return false;
        }
        let linked = self.with_mates(&items[0]);
        linked.len() == items.len() && items.iter().all(|id| linked.contains(id))
    }

    /// Moves a selection. Everything keeps its distance in time and across tracks and has to find
    /// room where it lands. With clips of the main track among them they move in time only, and the
    /// items linked to those go along. Captions move only among themselves.
    pub fn move_group(&self, items: &[Id], drag: &Drag, snap: Option<&Snap>) -> Planned<GroupMove> {
        let is_captions = |spot: &Spot| spot.item.item_type == ItemType::Captions;
        let mut spots = self.find_all(items);
        if !spots.iter().all(is_captions) {
            spots.retain(|spot| !is_captions(spot));
        }
        if spots.is_empty() {
            return Err("Nothing to move.".to_owned());
        }
        spots.iter().try_for_each(Spot::check_unlocked)?;
        let is_on_main = spots.iter().any(Spot::is_main);
        let drag = Drag {
            lanes_down: if is_on_main { 0 } else { drag.lanes_down },
            ..*drag
        };

        let earliest = spots
            .iter()
            .map(|spot| spot.start)
            .fold(f64::INFINITY, f64::min);
        let wanted = round(drag.frames);
        let mut shift = f64::max(wanted, -earliest);
        let edges = spots
            .iter()
            .flat_map(|spot| [spot.start + shift, spot.end() + shift]);
        let snapped = nearest(snap, edges);
        if let Some(snapped) = snapped {
            shift = f64::max(-earliest, shift + snapped.shift);
        }
        if let Some(spot) = self.lands_on_main(&spots, &drag) {
            let put = self.put_on_main(&spot.item.id, Some(spot.start + shift))?;
            return Ok(GroupMove {
                plan: put.plan,
                shift,
                snap_at: None,
            });
        }
        let ops = self.ops_of_move(&spots, &drag, shift)?;
        let snapped = snapped.filter(|snapped| shift - wanted == snapped.shift);
        Ok(GroupMove {
            plan: Plan::new(ops, format!("Move {} items", spots.len())),
            shift,
            snap_at: snapped.map(|snapped| snapped.at),
        })
    }

    fn lands_on_main<'a>(&self, spots: &'a [Spot<'a>], drag: &Drag) -> Option<&'a Spot<'a>> {
        if drag.lanes_down == 0 {
            return None;
        }
        spots.iter().find(|spot| {
            let over = drag.lane_over(&spot.track.id);
            let over = over.and_then(|over| self.track(over));
            over.is_some_and(|track| track.is_main())
        })
    }

    fn ops_of_move(&self, spots: &[Spot], drag: &Drag, shift: Frame) -> Result<Vec<Op>, String> {
        let (main, free): (Vec<&Spot>, Vec<&Spot>) = spots.iter().partition(|spot| spot.is_main());
        let on_main: HashSet<_> = main.iter().map(|spot| spot.item.id.clone()).collect();
        let mut ops = match main.first() {
            Some(first) if shift != 0.0 => shift_main_items(first.track, &on_main, shift).ops,
            _ => Vec::new(),
        };
        let follows = |spot: &Spot| {
            let mut mates = self.mates(&spot.item.id);
            mates.any(|mate| on_main.contains(&mate.item.id))
        };
        let free: Vec<_> = free.into_iter().filter(|spot| !follows(spot)).collect();
        // Sounds that follow the clips are away, or in the way, only once those have moved.
        let after = self.draft(&ops)?;
        let moving = free.iter().map(|spot| spot.item.id.as_str()).collect();
        let mut landings = HashMap::new();
        for spot in free {
            let own = spot.track.id.as_str();
            let is_beside = !drag.lanes.iter().any(|lane| lane == own);
            let over = if drag.lanes_down == 0 || is_beside {
                Some(own)
            } else {
                drag.lane_over(own)
            };
            let target = over.and_then(|over| self.track(over));
            let target = target.ok_or("There's no track there for all of them.")?;
            if target.is_main() {
                return Err(
                    "A group can't be dropped on the main track: move clips onto it one at a time."
                        .to_owned(),
                );
            }
            if !fits_track(spot.item.item_type, target) {
                return Err(misfit(spot.item, target));
            }
            if target.locked == Some(true) {
                return Err(locked_track(target));
            }
            let landing = landings
                .entry(target.id.as_str())
                .or_insert_with(|| Landing::new(&after, &target.id, &moving));
            let start = spot.start + shift;
            if !landing.take(start, spot.item.duration) {
                return Err(format!(
                    "Something on the {} track is in the way.",
                    target.name
                ));
            }
            let is_same_track = target.id == spot.track.id;
            if shift != 0.0 || !is_same_track {
                let track = (!is_same_track).then_some(target.id.as_str());
                ops.push(move_to(&spot.item.id, track, start));
            }
        }
        Ok(ops)
    }

    /// Trims the edge of an item, then the same edge of the others of its group by the same frames,
    /// each within its own limits.
    pub fn trim_group(
        &self,
        item: &str,
        edge: Edge,
        by: Frame,
        snap: Option<&Snap>,
    ) -> Planned<Trim> {
        let mut first = self.trim(item, edge, by, snap)?;
        let (Some(spot), false) = (self.find(item), first.plan.is_empty()) else {
            return Ok(first);
        };
        let moved = match edge {
            Edge::Start => first.start - spot.start,
            Edge::End => first.duration - spot.item.duration,
        };
        let Ok(mut current) = self.draft(&first.plan.ops) else {
            return Ok(first);
        };
        let own = first.plan.ops.len();
        let group = self.with_groups(&[item.to_owned()]);
        for other in group.iter().filter(|other| *other != item) {
            let desk = Desk::new(Arc::clone(&current));
            let Ok(trim) = desk.trim(other, edge, moved, None) else {
                continue;
            };
            let Ok(next) = desk.draft(&trim.plan.ops) else {
                continue;
            };
            current = next;
            first.plan.ops.extend(trim.plan.ops);
        }
        if first.plan.ops.len() > own {
            let group = spot.item.group.as_deref().unwrap_or_default();
            first.plan.summary = format!("Trim group {group}");
        }
        Ok(first)
    }

    /// Puts items beside the main track into a group of their own.
    pub fn group(&self, items: &[Id]) -> Planned {
        let spots = self.grouped(items)?.into_iter();
        let spots =
            spots.filter(|spot| !spot.is_main() && spot.item.item_type != ItemType::Captions);
        let spots: Vec<_> = spots.collect();
        if spots.len() < 2 {
            return Err("Select two or more items off the main track to group them.".to_owned());
        }
        let members: Vec<_> = spots.iter().map(|spot| spot.item.id.clone()).collect();
        let group = group_around(self.project(), &members[0], &members);
        let join = |spot: &Spot| Fields::new().text("group", &group).update(&spot.item.id);
        let ops = spots.iter().map(join).collect();
        Ok(Plan::new(ops, format!("Group {} items", spots.len())))
    }

    pub fn ungroup(&self, items: &[Id]) -> Planned {
        let has_group = |spot: &Spot| {
            let group = spot.item.group.as_ref();
            group.is_some_and(|group| !group.is_empty())
        };
        let spots = self.grouped(items)?.into_iter().filter(has_group);
        let spots: Vec<_> = spots.collect();
        if spots.is_empty() {
            return Err("That isn't a group.".to_owned());
        }
        let leave = |spot: &Spot| Fields::new().null("group").update(&spot.item.id);
        let ops = spots.iter().map(leave).collect();
        Ok(Plan::new(ops, format!("Ungroup {} items", spots.len())))
    }

    fn grouped(&self, items: &[Id]) -> Result<Vec<Spot<'_>>, String> {
        let all = self.with_groups(items);
        let spots: Vec<_> = all.iter().filter_map(|id| self.find(id)).collect();
        spots.iter().try_for_each(Spot::check_unlocked)?;
        Ok(spots)
    }
}
