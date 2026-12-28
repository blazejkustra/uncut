use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{DeleteItem, Id, Item, ItemType, Op};

use super::desk::{Desk, Spot};
use super::fields::move_to;
use super::retime_graphics::with_graphic_retime;
use super::{Plan, Planned, drop_transitions};
use crate::arrange::{keep_places, pass_on_gaps};

impl Desk {
    fn deletable(&self, items: &[Id]) -> Result<Vec<Spot<'_>>, String> {
        let spots = self.find_all(items);
        if spots.is_empty() {
            return Err("Select an item to delete it.".to_owned());
        }
        spots.iter().try_for_each(Spot::check_unlocked)?;
        Ok(spots)
    }

    /// Deletes items, which leave their space, on the main track too.
    pub fn delete(&self, items: &[Id]) -> Planned {
        let spots = self.deletable(items)?;
        let gone: HashSet<_> = spots.iter().map(|spot| spot.item.id.as_str()).collect();
        let main: Vec<_> = spots.iter().filter(|spot| spot.is_main()).collect();
        let next = main.iter().filter_map(|spot| next_kept(spot, &gone));
        let mut ops = drop_transitions(next.map(|item| &**item));
        ops.extend(spots.iter().map(delete_op));
        if let Some(spot) = main.first() {
            ops.extend(keep_places(spot.track, &gone));
        }
        Ok(Plan::new(ops, summary("Delete", &spots)))
    }

    /// Deletes items and closes up: what is after them on their tracks moves left by their length.
    pub fn delete_closing_up(&self, items: &[Id]) -> Planned {
        let spots = self.deletable(items)?;
        let gone: HashSet<_> = spots.iter().map(|spot| spot.item.id.as_str()).collect();
        let after = spots.iter().filter(|spot| spot.is_main());
        let after = after.filter_map(Spot::next);
        let after = after.filter(|item| !gone.contains(item.id.as_str()));
        let mut ops = drop_transitions(after.map(|item| &**item));
        ops.extend(spots.iter().map(delete_op));
        if let Some(main) = self.project().main_track() {
            ops.extend(pass_on_gaps(main, &gone));
        }
        for lane in 0..self.project().tracks.len() {
            ops.extend(self.close_up(lane, &spots, &gone)?);
        }
        Ok(Plan::new(
            with_graphic_retime(self.project(), ops).ops,
            summary("Ripple delete", &spots),
        ))
    }

    /// Moves what is after deleted items on a track beside the main one.
    fn close_up(
        &self,
        lane: usize,
        deleted: &[Spot],
        gone: &HashSet<&str>,
    ) -> Result<Vec<Op>, String> {
        let deleted = deleted
            .iter()
            .filter(|spot| spot.lane == lane && !spot.is_main() && !is_captions(spot.item));
        let mut deleted: Vec<_> = deleted.collect();
        deleted.sort_by(|one, other| one.end().total_cmp(&other.end()));
        if deleted.is_empty() {
            return Ok(Vec::new());
        }
        let mut freed = 0.0;
        let freed_to = deleted.iter().map(|spot| {
            freed += spot.item.duration;
            freed
        });
        let freed_to: Vec<_> = freed_to.collect();
        let mut ops = Vec::new();
        for spot in self.spots_on(lane) {
            if gone.contains(spot.item.id.as_str()) || is_captions(spot.item) {
                continue;
            }
            let before = deleted.partition_point(|other| other.end() <= spot.start);
            let Some(back) = before.checked_sub(1).map(|last| freed_to[last]) else {
                continue;
            };
            if spot.is_locked() {
                return Err("A locked item after it can't move to close the gap.".to_owned());
            }
            ops.push(move_to(&spot.item.id, None, spot.start - back));
        }
        Ok(ops)
    }
}

/// They stay where the speech is.
fn is_captions(item: &Item) -> bool {
    item.item_type == ItemType::Captions
}

/// The item after this one that isn't deleted too.
fn next_kept<'a>(spot: &Spot<'a>, gone: &HashSet<&str>) -> Option<&'a Arc<Item>> {
    let mut after = spot.track.items[spot.index + 1..].iter();
    after.find(|item| !gone.contains(item.id.as_str()))
}

fn delete_op(spot: &Spot) -> Op {
    DeleteItem::new(spot.item.id.clone()).into()
}

fn summary(what: &str, spots: &[Spot]) -> String {
    match spots {
        [only] => format!("{what} {}", only.item.id),
        _ => format!("{what} {} items", spots.len()),
    }
}
