use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::number::round;
use uncut_model::timeline::fits_track;
use uncut_model::{DeleteTrack, Frame, Id, Item, ItemType, Op, Track, TrackKind};

use super::desk::{Desk, Spot, home_kind};
use super::fields::{NewTrack, move_to, move_to_slot};
use super::room::{Busy, free_name, is_free, track_id_base, track_name};
use super::snap::{Snap, Snapped, nearest};
use super::{Plan, Planned, TRACK_GONE, drop_transitions, locked_track};
use crate::arrange::{gap_ops, taken_ids, unique_id};

/// A move of one item, and where it lands.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub plan: Plan,
    pub track: Id,
    pub start: Frame,
    /// Its place among the clips, on the main track.
    pub index: Option<usize>,
    /// The frame it stuck to.
    pub snap_at: Option<Frame>,
}

/// Where a new track goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewTrackPlace {
    /// Above every other track. A sound goes above the sound tracks only.
    Top,
    /// Under every other track. A picture or text stays above the sound tracks.
    Bottom,
    At(usize),
}

/// Towards the viewer or away from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerStep {
    Forward,
    Backward,
}

pub(super) fn misfit(item: &Item, track: &Track) -> String {
    format!(
        "A {} item can't go on the {} track.",
        item.item_type, track.name
    )
}

/// Where something of this length starts when it's dropped at `wanted`: at a frame an edge of it
/// sticks to, and never before the timeline does.
fn snapped_start(wanted: Frame, duration: Frame, snap: Option<&Snap>) -> (Frame, Option<Snapped>) {
    let start = f64::max(0.0, round(wanted));
    let snapped = nearest(snap, [start, start + duration]);
    let shift = snapped.map_or(0.0, |snapped| snapped.shift);
    (f64::max(0.0, start + shift), snapped)
}

impl Desk {
    /// Moves an item to `start` on a track. Off the main track it takes the nearest free place. On
    /// it it goes into the slot its middle is over, right after the clip before it when that
    /// reaches there; the others stay, and one it lands on is pushed later. No ops when it lands
    /// where it is.
    pub fn move_item(
        &self,
        item: &str,
        track: &str,
        start: Frame,
        snap: Option<&Snap>,
    ) -> Planned<Move> {
        let spot = self.editable(item)?;
        let lane = self.lane_of(track).ok_or(TRACK_GONE)?;
        let target = &self.project().tracks[lane];
        if !fits_track(spot.item.item_type, target) {
            return Err(misfit(spot.item, target));
        }
        if target.locked == Some(true) {
            return Err(locked_track(target));
        }
        let (start, snapped) = snapped_start(start, spot.item.duration, snap);
        if target.is_main() {
            return Ok(self.move_on_main(&spot, lane, start, snapped));
        }
        let landing = Busy::new(target, Some(item)).nearest_free(start, spot.item.duration);
        let is_same_track = target.id == spot.track.id;
        let plan = if is_same_track && landing == spot.start {
            Plan::default()
        } else {
            let track = (!is_same_track).then_some(track);
            let mut ops = cut_left_by(&spot);
            ops.push(move_to(item, track, landing));
            Plan::new(ops, format!("Move {item}"))
        };
        let snapped = snapped.filter(|_| landing == start);
        Ok(Move {
            plan,
            track: track.to_owned(),
            start: landing,
            index: None,
            snap_at: snapped.map(|snapped| snapped.at),
        })
    }

    fn move_on_main(
        &self,
        spot: &Spot,
        lane: usize,
        start: Frame,
        snapped: Option<Snapped>,
    ) -> Move {
        let moved = spot.item;
        let main = &self.project().tracks[lane];
        let is_same_track = main.id == spot.track.id;
        let others = self.spots_on(lane);
        let others: Vec<_> = others.filter(|other| other.item.id != moved.id).collect();
        let middle = start + moved.duration / 2.0;
        let is_before = |other: &&Spot| other.start + other.item.duration / 2.0 < middle;
        let index = others.iter().filter(is_before).count();
        let mut order: Vec<_> = others.iter().map(|other| Arc::clone(other.item)).collect();
        order.insert(index, Arc::clone(moved));

        let starts: HashMap<_, _> = others
            .iter()
            .map(|other| (other.item.id.as_str(), other.start))
            .collect();
        let wanted = |at: Frame| {
            let starts = &starts;
            move |item: &Item| starts.get(item.id.as_str()).copied().unwrap_or(at)
        };
        let gaps = gap_ops(&order, wanted(start), &HashSet::from([moved.id.clone()]));
        let landing = gaps.starts[&moved.id];
        let is_same_slot = is_same_track && index == spot.index;
        let snapped = snapped.filter(|_| landing == start);
        let answer = |plan| Move {
            plan,
            track: main.id.clone(),
            start: landing,
            index: Some(index),
            snap_at: snapped.map(|snapped| snapped.at),
        };
        if is_same_slot && landing == spot.start {
            return answer(Plan::default());
        }

        let after_gap: HashSet<_> = gaps.ops.iter().filter_map(item_after_gap).collect();
        let following = spot.next().filter(|_| spot.is_main());
        let pushed_on = others.get(index).map(|other| other.item);
        let late = others
            .iter()
            .map(|other| other.item)
            .filter(|item| after_gap.contains(item.id.as_str()));
        let changed = [Some(moved), following, pushed_on];
        let mut ops = drop_transitions(
            changed
                .into_iter()
                .flatten()
                .chain(late)
                .map(|item| &**item),
        );
        if is_same_slot {
            ops.extend(gap_ops(&order, wanted(landing), &HashSet::new()).ops);
        } else {
            let track = (!is_same_track).then_some(main.id.as_str());
            ops.push(move_to_slot(&moved.id, track, index));
            ops.extend(gaps.ops);
        }
        answer(Plan::new(ops, format!("Move {}", moved.id)))
    }

    /// Moves an item onto a new track of its kind.
    pub fn move_to_new_track(
        &self,
        item: &str,
        place: NewTrackPlace,
        start: Frame,
        snap: Option<&Snap>,
    ) -> Planned<Move> {
        let spot = self.editable(item)?;
        if spot.item.item_type == ItemType::Captions {
            return Err("Captions stay on their own track.".to_owned());
        }
        let kind = home_kind(spot.item.item_type);
        let (start, snapped) = snapped_start(start, spot.item.duration, snap);
        let new = self.new_track(kind);
        let mut ops = vec![new.at(self.index_of_new(kind, place))];
        ops.extend(cut_left_by(&spot));
        ops.push(move_to(item, Some(&new.id), start));
        Ok(Move {
            plan: Plan::new(ops, format!("Move {item} to a new track")),
            track: new.id,
            start,
            index: None,
            snap_at: snapped.map(|snapped| snapped.at),
        })
    }

    pub(super) fn new_track(&self, kind: TrackKind) -> NewTrack {
        let project = self.project();
        let names = project.tracks.iter().map(|track| track.name.as_str());
        NewTrack {
            id: unique_id(track_id_base(kind), &mut taken_ids(project)),
            kind,
            name: free_name(names, track_name(kind)),
        }
    }

    fn index_of_new(&self, kind: TrackKind, place: NewTrackPlace) -> usize {
        let tracks = &self.project().tracks;
        let is_sound = |track: &Arc<Track>| track.kind == TrackKind::Audio;
        match place {
            NewTrackPlace::At(index) => index.min(tracks.len()),
            NewTrackPlace::Top if kind == TrackKind::Audio => {
                tracks.iter().position(is_sound).unwrap_or(tracks.len())
            }
            NewTrackPlace::Top => 0,
            NewTrackPlace::Bottom if kind == TrackKind::Audio => tracks.len(),
            NewTrackPlace::Bottom => {
                let last = tracks.iter().rposition(|track| !is_sound(track));
                last.map_or(0, |last| last + 1)
            }
        }
    }

    /// Where a new track goes for an item dragged onto a lane that can't take it: a picture right
    /// under a text track, a text right over a video track. None where a plain move does, and for
    /// sounds and captions.
    pub fn new_track_over(&self, item: &Item, over: &str) -> Option<usize> {
        let lane = self.lane_of(over)?;
        let over = &self.project().tracks[lane];
        let kind = home_kind(item.item_type);
        let stays = item.item_type == ItemType::Captions || kind == TrackKind::Audio;
        let is_taken = fits_track(item.item_type, over) && over.locked != Some(true);
        if stays || over.kind == TrackKind::Audio || is_taken {
            return None;
        }
        Some(if kind == TrackKind::Text {
            lane
        } else {
            lane + 1
        })
    }

    /// Moves a picture or a text one layer up or down: onto the next track that way when that is
    /// free there, else onto a new one past it. A track it leaves empty goes.
    pub fn move_layer(&self, item: &str, step: LayerStep) -> Planned<Move> {
        let spot = self.editable(item)?;
        if spot.is_main() {
            return Err("Clips on the main track are the base layer: drag one up off Main to put it over the others.".to_owned());
        }
        if spot.item.item_type == ItemType::Captions || spot.track.kind == TrackKind::Audio {
            return Err("Only pictures and text have layers.".to_owned());
        }
        let is_forward = step == LayerStep::Forward;
        let next = self.next_layer(spot.lane, step);
        let is_alone = spot.track.items.len() == 1;
        if next.is_none() && is_alone {
            let end = if is_forward {
                "on top"
            } else {
                "at the bottom"
            };
            return Err(format!("It's already {end}."));
        }
        let (new, target) = match next.filter(|next| self.takes_layer(*next, &spot)) {
            Some(next) => (None, self.project().tracks[next].id.clone()),
            None => {
                let new = self.new_track(home_kind(spot.item.item_type));
                let index = match next {
                    Some(next) if is_forward => next,
                    None if is_forward => 0,
                    _ => next.unwrap_or(spot.lane) + 1,
                };
                (Some(new.at(index)), new.id)
            }
        };
        let mut ops: Vec<_> = new.into_iter().collect();
        ops.push(move_to(item, Some(&target), spot.start));
        if is_alone {
            ops.push(DeleteTrack::new(spot.track.id.clone()).into());
        }
        let name = spot.item.name.as_ref().unwrap_or(&spot.item.id);
        let summary = if is_forward {
            format!("Bring {name} forward")
        } else {
            format!("Send {name} backward")
        };
        Ok(Move {
            plan: Plan::new(ops, summary),
            track: target,
            start: spot.start,
            index: None,
            snap_at: None,
        })
    }

    /// The next track that isn't for sound.
    fn next_layer(&self, lane: usize, step: LayerStep) -> Option<usize> {
        let tracks = &self.project().tracks;
        let is_layer = |lane: &usize| tracks[*lane].kind != TrackKind::Audio;
        match step {
            LayerStep::Forward => (0..lane).rev().find(is_layer),
            LayerStep::Backward => (lane + 1..tracks.len()).find(is_layer),
        }
    }

    fn takes_layer(&self, lane: usize, spot: &Spot) -> bool {
        let track = &self.project().tracks[lane];
        fits_track(spot.item.item_type, track)
            && track.locked != Some(true)
            && !track.is_main()
            && is_free(track, spot.start, spot.item.duration)
    }
}

/// A clip that leaves the main track takes the transition out of it along.
fn cut_left_by(spot: &Spot) -> Vec<Op> {
    let next = spot.next().filter(|_| spot.is_main());
    drop_transitions(next.map(|item| &**item))
}

/// The item that an op leaves with a gap before it.
fn item_after_gap(op: &Op) -> Option<&str> {
    match op {
        Op::UpdateItem(op) if op.set.get("gap") != Some(&Value::Null) => Some(&op.item),
        _ => None,
    }
}
