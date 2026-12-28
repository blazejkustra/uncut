use std::collections::HashSet;

use indexmap::IndexSet;
use uncut_compat::number::round;
use uncut_model::{Frame, Id, Item, ItemType, MoveItem, Op};

use super::desk::{Desk, Spot, try_sentence};
use super::fields::Fields;
use super::{Plan, Planned};
use crate::arrange::{link_set, solo_items, unique_id, update_item};
use crate::links::{can_drift, link_names};
use crate::words::item_label;

/// "+12f", "-3f": how far out of sync an item is.
pub fn drift_label(frames: Frame) -> String {
    let sign = if frames > 0.0 { "+" } else { "-" };
    format!("{sign}{}f", frames.abs())
}

impl Desk {
    /// Links clips and sounds, which then move, trim and split together. They leave the links they
    /// were in.
    pub fn link(&self, items: &[Id]) -> Planned {
        let chosen = self.find_all(items);
        if chosen.len() < 2 {
            return Err("Select two or more clips or sounds to link them.".to_owned());
        }
        let can_link =
            |spot: &Spot| matches!(spot.item.item_type, ItemType::Clip | ItemType::Audio);
        if !chosen.iter().all(can_link) {
            return Err("Only clips and sounds can be linked.".to_owned());
        }
        if chosen.iter().any(Spot::is_locked) {
            return Err("Unlock them first: a locked item can't be linked.".to_owned());
        }
        let ids: IndexSet<_> = chosen.iter().map(|spot| spot.item.id.as_str()).collect();
        if self.is_whole_link(&ids) {
            return Err("They're already linked.".to_owned());
        }
        let link = unique_id("link", &mut link_names(self.project()));
        let join = |spot: &Spot| update_item(&spot.item.id, link_set(Some(&link), spot.item));
        let mut ops: Vec<_> = chosen.iter().map(join).collect();
        ops.extend(self.unlink_left_alone(&ids));
        Ok(Plan::new(ops, format!("Link {} items", chosen.len())))
    }

    /// Whether these items are all the items of one link.
    fn is_whole_link(&self, ids: &IndexSet<&str>) -> bool {
        let Some(first) = ids.first() else {
            return false;
        };
        let mates: Vec<_> = self
            .mates(first)
            .map(|mate| mate.item.id.as_str())
            .collect();
        mates.len() + 1 == ids.len() && mates.iter().all(|mate| ids.contains(mate))
    }

    /// Takes items out of their links.
    pub fn unlink(&self, items: &[Id]) -> Planned {
        let chosen = self.find_all(items).into_iter();
        let chosen: Vec<_> = chosen
            .filter(|spot| self.is_linked(&spot.item.id))
            .collect();
        if chosen.is_empty() {
            return Err("Nothing selected is linked.".to_owned());
        }
        let mut leaving: IndexSet<_> = chosen.iter().map(|spot| spot.item.id.as_str()).collect();
        // In an old one-way link only the followers name it: they let go of their leader.
        for leader in &chosen {
            let mates = self.mates(&leader.item.id);
            let followers =
                mates.filter(|mate| mate.item.linked_to.as_ref() == Some(&leader.item.id));
            leaving.extend(followers.map(|mate| mate.item.id.as_str()));
        }
        let spots: Vec<_> = leaving.iter().filter_map(|id| self.find(id)).collect();
        if let Some(locked) = spots.iter().find(|spot| spot.is_locked()) {
            let label = item_label(self.project(), &locked.item.id);
            return Err(format!("{label} is locked. Unlock it to unlink it."));
        }
        let mut ops: Vec<_> = spots
            .iter()
            .filter_map(|spot| unlink_op(spot.item))
            .collect();
        ops.extend(self.unlink_left_alone(&leaving));
        let summary = match &chosen[..] {
            [only] => format!("Unlink {}", only.item.id),
            _ => format!("Unlink {} items", chosen.len()),
        };
        Ok(Plan::new(ops, summary))
    }

    /// An item left alone in its link once these are out of it leaves it too.
    pub(super) fn unlink_left_alone(&self, leaving: &IndexSet<&str>) -> Vec<Op> {
        let mut seen = HashSet::new();
        let mut ops = Vec::new();
        for id in leaving {
            let rest: Vec<_> = self
                .mates(id)
                .filter(|mate| !leaving.contains(mate.item.id.as_str()))
                .collect();
            let [alone] = rest[..] else {
                continue;
            };
            if seen.insert(&alone.item.id) && !alone.is_locked() {
                ops.extend(unlink_op(alone.item));
            }
        }
        ops
    }

    /// How many frames later an item plays the same media than an item it's linked to. None without
    /// one that plays it at the same speed.
    pub fn drift(&self, item: &str) -> Option<Frame> {
        let spot = self.find(item).filter(|spot| can_drift(spot.item))?;
        let speed = |item: &Item| item.speed.unwrap_or(1.0);
        let own_speed = speed(spot.item);
        let mates = self.mates(item).filter(|mate| {
            can_drift(mate.item)
                && mate.item.media == spot.item.media
                && mate.item.is_reversed() == spot.item.is_reversed()
                && speed(mate.item) == own_speed
        });
        let mate = mates.min_by_key(|mate| mate.item.item_type == spot.item.item_type)?;
        Some(round(offset(&spot) - offset(&mate)))
    }

    /// Refuses an edit that moves an item off what it's linked to, because that is locked and can't go
    /// along. An item that the edit sets apart may go.
    pub fn check_locked_mates(&self, ops: &[Op]) -> Result<(), String> {
        let is_held = |spot: &Spot| spot.is_locked() && self.is_linked(&spot.item.id);
        let held: Vec<_> = self.spots().filter(is_held).collect();
        if held.is_empty() {
            return Ok(());
        }
        let Ok(after) = self.draft(ops) else {
            return Ok(());
        };
        let after = Self::new(after);
        let apart: HashSet<_> = solo_items(ops).collect();
        let is_led = |mate: &Spot| !mate.is_locked() && !apart.contains(mate.item.id.as_str());
        for spot in held {
            let mut mates = self.mates(&spot.item.id).filter(is_led);
            if mates.any(|mate| self.leaves(&mate, &spot, &after)) {
                spot.check_unlocked()?;
            }
        }
        Ok(())
    }

    /// Whether an item plays at another moment of the one that it's linked to.
    fn leaves(&self, item: &Spot, from: &Spot, after: &Self) -> bool {
        let ids = [item, from].map(|spot| spot.item.id.as_str());
        let [Some(item_now), Some(from_now)] = ids.map(|id| after.find(id)) else {
            return false;
        };
        let stays_linked = after.mates(ids[0]).any(|mate| mate.item.id == ids[1]);
        if !stays_linked || item_now.item.media != item.item.media {
            return false;
        }
        if !self.plays_a_time(item) {
            return item_now.start != item.start && item_now.end() != item.end();
        }
        let pace = |spot: &Spot| {
            let item = spot.item;
            (item.speed, item.speed_keys.clone(), item.is_reversed())
        };
        if pace(item) != pace(&item_now) {
            return true;
        }
        let lag = |one: &Spot, other: &Spot| offset(one) - offset(other);
        let now = lag(&item_now, &from_now);
        (now - lag(item, from)).abs() >= 1.0 && now.abs() >= 1.0
    }

    /// Moves a linked item so that it plays the same moment as its mate again. The one on the main
    /// track stays.
    pub fn move_into_sync(&self, item: &str) -> Planned {
        let drift = self.drift(item).filter(|drift| *drift != 0.0);
        let (Some(drift), Some(spot)) = (drift, self.find(item)) else {
            return Err("It's in sync with what it's linked to.".to_owned());
        };
        let (target, by) = if spot.is_main() {
            let mut mates = self.mates(item);
            let mate = mates.find(|mate| self.drift(&mate.item.id) == Some(-drift));
            (mate, drift)
        } else {
            (Some(spot), -drift)
        };
        let target = target
            .filter(|target| !target.is_main())
            .ok_or("Both are on the main track: move one off it first.")?;
        if target.is_locked() {
            let label = item_label(self.project(), &target.item.id);
            return Err(format!("{label} is locked. Unlock it to move it."));
        }
        let start = target.start + by;
        if start < 0.0 {
            return Err(
                "It would have to start before the timeline does: trim its start first.".to_owned(),
            );
        }
        let op = MoveItem {
            start: Some(start),
            solo: Some(true),
            ..MoveItem::new(target.item.id.clone())
        };
        let ops = vec![op.into()];
        try_sentence(self.project(), &ops).map_err(|_| {
            format!(
                "There's no room on the {} track to move it into sync.",
                target.track.name
            )
        })?;
        Ok(Plan::new(ops, format!("Move {} into sync", target.item.id)))
    }
}

/// Where the media of an item would start.
fn offset(spot: &Spot) -> Frame {
    spot.start - spot.item.in_frame.unwrap_or(0.0) / spot.item.speed.unwrap_or(1.0)
}

fn unlink_op(item: &Item) -> Option<Op> {
    let is_set = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
    let set = Fields::new()
        .when(is_set(&item.link), |fields| fields.null("link"))
        .when(is_set(&item.linked_to), |fields| fields.null("linkedTo"));
    (!set.is_empty()).then(|| set.update(&item.id))
}
