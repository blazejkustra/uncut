use uncut_compat::number::round;
use uncut_model::transition::overlaps;
use uncut_model::{Edge, Frame, ItemType, MediaKind, TimedModule, TrimItem};

use super::desk::{Desk, Spot};
use super::room::Busy;
use super::snap::{Snap, nearest};
use super::{Plan, Planned};
use crate::component::is_drawn;
use crate::source::known_length;

/// A trim, and what the item becomes.
#[derive(Clone, Debug, PartialEq)]
pub struct Trim {
    pub plan: Plan,
    pub start: Frame,
    pub duration: Frame,
    /// The frame the edge stuck to.
    pub snap_at: Option<Frame>,
}

/// How far an edge may move: earlier (0 or less) and later (0 or more).
#[derive(Clone, Copy, Debug)]
struct Reach {
    earliest: Frame,
    latest: Frame,
}

/// The transitions at the two ends of a main clip.
#[derive(Clone, Copy, Default)]
struct Cuts<'a> {
    into: Option<&'a TimedModule>,
    out: Option<&'a TimedModule>,
}

impl<'a> Cuts<'a> {
    fn of(spot: &Spot<'a>) -> Self {
        if !spot.is_main() {
            return Self::default();
        }
        Self {
            into: spot.item.transition_in.as_ref(),
            out: spot.next().and_then(|next| next.transition_in.as_ref()),
        }
    }
}

fn length_of(transition: Option<&TimedModule>) -> Frame {
    transition.map_or(0.0, |transition| transition.duration)
}

/// The media a transition plays past the cut.
fn handle_of(transition: Option<&TimedModule>) -> Frame {
    let overlapping = transition.filter(|transition| overlaps(&transition.module));
    (length_of(overlapping) / 2.0).ceil()
}

impl Desk {
    /// Moves an edge by frames, to the right when positive: as far as the media, the neighbours on
    /// a track beside the main one, and the item's own fades, keys, moves and transitions allow. A
    /// main clip keeps its start, and the clips after it move along.
    pub fn trim(&self, item: &str, edge: Edge, by: Frame, snap: Option<&Snap>) -> Planned<Trim> {
        let spot = self.editable(item)?;
        let from = match edge {
            Edge::Start => spot.start,
            Edge::End => spot.end(),
        };
        let mut wanted = round(by);
        let snapped = nearest(snap, [from + wanted]);
        wanted += snapped.map_or(0.0, |snapped| snapped.shift);

        let reach = match edge {
            Edge::Start => self.reach_of_start(&spot),
            Edge::End => self.reach_of_end(&spot),
        };
        let (earliest, latest) = (reach.earliest.min(0.0), reach.latest.max(0.0));
        let moved = wanted.max(earliest).min(latest);
        let shorter_by = match edge {
            Edge::Start => moved,
            Edge::End => -moved,
        };
        let moves_start = edge == Edge::Start && !spot.is_main();
        let plan = if moved == 0.0 {
            Plan::default()
        } else {
            let trim = TrimItem::new(item.to_owned(), edge, shorter_by);
            Plan::new(vec![trim.into()], format!("Trim {item}"))
        };
        Ok(Trim {
            plan,
            start: spot.start + if moves_start { moved } else { 0.0 },
            duration: spot.item.duration - shorter_by,
            snap_at: snapped
                .filter(|_| moved == wanted)
                .map(|snapped| snapped.at),
        })
    }

    fn reach_of_start(&self, spot: &Spot) -> Reach {
        let item = spot.item;
        let cuts = Cuts::of(spot);
        let media = self.media_of(item);
        let is_video = media.is_some_and(|media| media.kind == MediaKind::Video);
        let mut earliest = f64::NEG_INFINITY;
        if self.plays_a_time(spot) {
            let handle = if is_video { handle_of(cuts.into) } else { 0.0 };
            let spare = item.in_frame.unwrap_or(0.0) - handle;
            earliest = (-spare / item.speed.unwrap_or(1.0)).ceil();
        }
        if !spot.is_main() {
            let busy = Busy::new(spot.track, Some(&item.id));
            let before = busy.spans().iter().map(|(_, end)| *end);
            let before = before.filter(|end| *end <= spot.start);
            let limit = before
                .map(|end| end - spot.start)
                .fold(-spot.start, f64::max);
            earliest = earliest.max(limit);
        }
        Reach {
            earliest,
            latest: item.duration - shortest(spot, &cuts, 0.0),
        }
    }

    fn reach_of_end(&self, spot: &Spot) -> Reach {
        let item = spot.item;
        let cuts = Cuts::of(spot);
        let media = self.media_of(item);
        let handle = handle_of(cuts.out);
        let is_free = item.loops == Some(true) || (item.hold == Some(true) && handle == 0.0);
        let length = media.filter(|media| media.kind != MediaKind::Image);
        let length = length.and_then(known_length).filter(|_| !is_free);
        let mut latest = length.map_or(f64::INFINITY, |length| {
            let is_video = media.is_some_and(|media| media.kind == MediaKind::Video);
            let handle = if is_video { handle } else { 0.0 };
            let rest = length - item.in_frame.unwrap_or(0.0) - handle;
            (rest / item.speed.unwrap_or(1.0) - item.duration).floor()
        });
        if !spot.is_main() {
            let end = spot.end();
            let busy = Busy::new(spot.track, Some(&item.id));
            let after = busy.spans().iter().map(|(start, _)| *start);
            let after = after.filter(|start| *start >= end);
            latest = after.map(|start| start - end).fold(latest, f64::min);
        }
        let is_still = media.is_some_and(|media| media.kind == MediaKind::Image);
        let is_overlay = item.item_type == ItemType::Text || is_drawn(item) || is_still;
        Reach {
            earliest: shortest(spot, &cuts, last_key(spot, is_overlay)) - item.duration,
            latest,
        }
    }

    /// Whether the item plays from a point in time, unlike a text or a still.
    fn plays_a_time(&self, spot: &Spot) -> bool {
        match self.media_of(spot.item) {
            Some(media) => media.kind != MediaKind::Image,
            None => spot.item.in_frame.is_some(),
        }
    }
}

/// The last key a trimmed end has to leave in the item. Overlays get their box keys cut instead.
fn last_key(spot: &Spot, is_overlay: bool) -> Frame {
    let keys = spot.item.keys.iter().flatten().map(|key| key.frame);
    let keys = keys.filter(|_| !is_overlay);
    let gain_keys = spot.item.gain_keys.iter().flatten().map(|key| key.frame);
    keys.chain(gain_keys).fold(0.0, f64::max)
}

/// How short an item may get. A transition needs twice its length on both sides of the cut.
fn shortest(spot: &Spot, cuts: &Cuts, last_key: Frame) -> Frame {
    let item = spot.item;
    let fades = item.fade_in.unwrap_or(0.0) + item.fade_out.unwrap_or(0.0);
    let moves = item.animation.iter().flat_map(|slots| slots.values());
    let longest_move = moves.map(|slot| slot.duration).fold(0.0, f64::max);
    let around_cuts = 2.0 * f64::max(length_of(cuts.into), length_of(cuts.out));
    [1.0, around_cuts, fades, longest_move, last_key]
        .into_iter()
        .fold(1.0, f64::max)
}
