use std::collections::HashSet;

use uncut_compat::number::round;
use uncut_model::{Frame, Id, ItemType, SplitItem};

use super::desk::{Desk, Spot};
use super::{GONE, Plan, Planned};
use crate::arrange::{taken_ids, unique_id, without_number};

/// A cut through items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Split {
    pub plan: Plan,
    /// The parts after the cut, one for each item in `plan`.
    pub new_ids: Vec<Id>,
}

impl Desk {
    /// Splits the selected items at the playhead, or with nothing selected everything there.
    /// Captions aren't split: they follow the speech.
    pub fn split(&self, selected: &[Id], playhead: Frame) -> Planned<Split> {
        let frame = playhead.floor();
        let selected = selected.iter().filter_map(|id| self.find(id));
        let selected = selected.filter(|spot| spot.item.item_type != ItemType::Captions);
        let selected: Vec<_> = selected.collect();
        if selected.is_empty() {
            return self.split_all(playhead);
        }
        let count = selected.len();
        let under = selected.into_iter().filter(|spot| spot.is_cut_at(frame));
        let under: Vec<_> = under.collect();
        if under.is_empty() {
            let items = if count > 1 { "items" } else { "item" };
            let them = if count > 1 { "them" } else { "it" };
            return Err(format!(
                "Move the playhead over the selected {items} to split {them}."
            ));
        }
        self.split_each(under, frame)
    }

    /// Splits everything at the playhead but captions and what is locked. When one of them can't be
    /// cut there, nothing is.
    pub fn split_all(&self, playhead: Frame) -> Planned<Split> {
        let frame = playhead.floor();
        let is_under = |spot: &Spot| {
            spot.item.item_type != ItemType::Captions && !spot.is_locked() && spot.is_cut_at(frame)
        };
        let under: Vec<_> = self.spots().filter(is_under).collect();
        if under.is_empty() {
            return Err("Put the playhead over an item to split it.".to_owned());
        }
        self.split_each(under, frame)
    }

    fn split_each(&self, spots: Vec<Spot>, frame: Frame) -> Planned<Split> {
        let mut taken = taken_ids(self.project());
        let mut split = Split::default();
        let targets = self.without_followers(spots);
        for spot in &targets {
            self.check_cut(spot, frame, "Move the playhead further from it.", false)?;
            let new_id = unique_id(without_number(&spot.item.id), &mut taken);
            let at = frame - spot.start;
            let op = SplitItem::new(spot.item.id.clone(), at, new_id.clone());
            split.plan.ops.push(op.into());
            split.new_ids.push(new_id);
        }
        split.plan.summary = match targets[..] {
            [only] => format!("Split {}", only.item.id),
            _ => format!("Split {} items at the playhead", targets.len()),
        };
        Ok(split)
    }

    /// The items without those that split along with a linked one before them.
    fn without_followers<'a>(&self, spots: Vec<Spot<'a>>) -> Vec<Spot<'a>> {
        let mut kept: HashSet<&str> = HashSet::new();
        let is_first = |spot: &Spot<'a>| {
            let mut mates = self.mates(&spot.item.id);
            if mates.any(|mate| kept.contains(mate.item.id.as_str())) {
                return false;
            }
            kept.insert(&spot.item.id);
            true
        };
        spots.into_iter().filter(is_first).collect()
    }

    /// Why an item can't be cut at a frame inside it. `alone`: without the items linked to it.
    fn check_cut(
        &self,
        spot: &Spot,
        frame: Frame,
        advice: &str,
        alone: bool,
    ) -> Result<(), String> {
        spot.check_unlocked()?;
        let mut mates = self.mates(&spot.item.id).filter(|_| !alone);
        if let Some(stuck) = mates.find(|mate| mate.is_locked() && mate.is_cut_at(frame)) {
            let what = match stuck.item.item_type {
                ItemType::Audio => "linked sound",
                _ => "linked clip",
            };
            let where_locked = if stuck.track.locked == Some(true) {
                format!("on the {} track, which is locked", stuck.track.name)
            } else {
                "locked".to_owned()
            };
            return Err(format!(
                "Its {what} is {where_locked}. Unlock it to cut the clip."
            ));
        }
        if !spot.is_main() {
            return Ok(());
        }
        let before = frame - spot.start;
        let after = spot.item.duration - before;
        let into = spot.item.transition_in.as_ref();
        let out = spot.next().and_then(|next| next.transition_in.as_ref());
        let is_short = |rest: Frame, transition: Option<&uncut_model::TimedModule>| {
            transition.is_some_and(|transition| rest < 2.0 * transition.duration)
        };
        if is_short(before, into) || is_short(after, out) {
            return Err(format!(
                "That's too close to a transition to split there. {advice}"
            ));
        }
        Ok(())
    }

    /// The blade: cuts the item it's pressed on. No ops at its edges.
    pub fn split_with_blade(&self, item: &str, frame: Frame, alone: bool) -> Planned<Split> {
        let spot = self.find(item).ok_or(GONE)?;
        if spot.item.item_type == ItemType::Captions {
            return Err("Captions follow the speech: cut the clip under them instead.".to_owned());
        }
        spot.check_unlocked()?;
        let frame = round(frame);
        if !spot.is_cut_at(frame) {
            return Ok(Split::default());
        }
        self.check_cut(&spot, frame, "Cut further from it.", alone)?;
        let new_id = unique_id(without_number(item), &mut taken_ids(self.project()));
        let op = SplitItem {
            solo: alone.then_some(true),
            ..SplitItem::new(item.to_owned(), frame - spot.start, new_id.clone())
        };
        Ok(Split {
            plan: Plan::new(vec![op.into()], format!("Split {item}")),
            new_ids: vec![new_id],
        })
    }
}
