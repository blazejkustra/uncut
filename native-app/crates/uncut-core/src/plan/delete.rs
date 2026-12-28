use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{DeleteItem, Frame, Id, Item, ItemType, Op, TrackKind};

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
    /// A linked item goes where its clip goes, however long what lay on its own track was.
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
        let closing = Closing::new(self, &spots, gone);
        for lane in 0..self.project().tracks.len() {
            ops.extend(closing.moves_on(lane)?);
        }
        Ok(Plan::new(
            with_graphic_retime(self.project(), ops).ops,
            summary("Ripple delete", &spots),
        ))
    }
}

/// How far what stays goes left when items are deleted.
struct Closing<'a> {
    desk: &'a Desk,
    gone: HashSet<&'a str>,
    /// On each track, where a deleted item ended and how much is freed up to there.
    freed: Vec<Vec<(Frame, Frame)>>,
}

impl<'a> Closing<'a> {
    fn new(desk: &'a Desk, deleted: &[Spot], gone: HashSet<&'a str>) -> Self {
        let mut freed = vec![Vec::new(); desk.project().tracks.len()];
        let mut deleted: Vec<_> = deleted
            .iter()
            .filter(|spot| !is_captions(spot.item))
            .collect();
        deleted.sort_by(|one, other| one.end().total_cmp(&other.end()));
        for spot in deleted {
            let lane: &mut Vec<(Frame, Frame)> = &mut freed[spot.lane];
            let before = lane.last().map_or(0.0, |(_, freed)| *freed);
            lane.push((spot.end(), before + spot.item.duration));
        }
        Self { desk, gone, freed }
    }

    fn back_on_its_track(&self, spot: &Spot) -> Frame {
        let freed = &self.freed[spot.lane];
        let before = freed.partition_point(|(end, _)| *end <= spot.start);
        before.checked_sub(1).map_or(0.0, |last| freed[last].1)
    }

    /// The linked item that this one follows: a clip of the main track, or the picture of a sound.
    fn leader_of(&self, spot: &Spot) -> Option<Spot<'a>> {
        let stays = |mate: &Spot| !self.gone.contains(mate.item.id.as_str());
        let mates: Vec<_> = self.desk.mates(&spot.item.id).filter(stays).collect();
        let picture = |mate: &&Spot| {
            spot.track.kind == TrackKind::Audio && mate.track.kind != TrackKind::Audio
        };
        let on_main = mates.iter().find(|mate| mate.is_main());
        on_main.or_else(|| mates.iter().find(picture)).copied()
    }

    /// The moves on a track beside the main one of what follows nothing.
    fn moves_on(&self, lane: usize) -> Result<Vec<Op>, String> {
        let mut spots: Vec<_> = self.desk.spots_on(lane).collect();
        if self.freed[lane].is_empty() || spots.iter().any(Spot::is_main) {
            return Ok(Vec::new());
        }
        spots.sort_by(|one, other| one.start.total_cmp(&other.start));
        spots.retain(|spot| !self.gone.contains(spot.item.id.as_str()) && !is_captions(spot.item));
        let mut ops = Vec::new();
        let mut end = 0.0;
        for spot in spots {
            let leader = self.leader_of(&spot);
            let back = self.back_on_its_track(leader.as_ref().unwrap_or(&spot));
            if back > 0.0 && spot.is_locked() {
                return Err("A locked item after it can't move to close the gap.".to_owned());
            }
            let start = match leader {
                Some(_) => spot.start - back,
                None => f64::max(spot.start - back, end),
            };
            if leader.is_none() && start != spot.start {
                ops.push(move_to(&spot.item.id, None, start));
            }
            end = f64::max(end, start + spot.item.duration);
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
