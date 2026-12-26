use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uncut_compat::json;
use uncut_model::timeline::resolve_starts;
use uncut_model::{Frame, Id, Item, JsonField, MediaKind, Op, Project};

use super::taken_ids;
use crate::edit::{EditError, apply_unchecked};
use crate::links::Placed;

/// The project before an edit, and after the ops so far.
pub struct Round<'a> {
    pub before: &'a Project,
    pub after: Arc<Project>,
    before_starts: HashMap<Id, Frame>,
    after_starts: HashMap<Id, Frame>,
    /// What each item before is cut into now, itself included, in time order.
    pieces: HashMap<Id, Vec<Arc<Item>>>,
}

/// The ids an edit can't give to a new item or link.
pub struct Taken {
    pub ids: HashSet<Id>,
    pub links: HashSet<String>,
}

impl<'a> Round<'a> {
    pub fn new(before: &'a Arc<Project>, ops: &[Op], taken: &mut Taken) -> Result<Self, EditError> {
        let after = apply_unchecked(before, ops)?;
        let splits = ops.iter().filter_map(|op| match op {
            Op::SplitItem(op) => Some((op.new_id.as_str(), op.item.as_str())),
            _ => None,
        });
        let cut_from: HashMap<_, _> = splits.collect();
        let after_starts = starts(&after);
        let mut pieces: HashMap<_, Vec<_>> = HashMap::new();
        for item in after.tracks.iter().flat_map(|track| &track.items) {
            let origin = origin_of(&item.id, &cut_from)?;
            pieces.entry(origin).or_default().push(Arc::clone(item));
        }
        for pieces in pieces.values_mut() {
            pieces.sort_by(|one, other| after_starts[&one.id].total_cmp(&after_starts[&other.id]));
        }
        taken.ids.extend(taken_ids(&after));
        Ok(Self {
            before,
            after,
            before_starts: starts(before),
            after_starts,
            pieces,
        })
    }

    pub fn start_before(&self, item: &Item) -> Frame {
        self.before_starts[&item.id]
    }

    pub fn start_after(&self, id: &str) -> Option<Frame> {
        self.after_starts.get(id).copied()
    }

    pub fn pieces_of(&self, item: &Item) -> &[Arc<Item>] {
        self.pieces.get(&item.id).map_or(&[], Vec::as_slice)
    }

    pub fn is_unchanged(&self, placed: &Placed) -> bool {
        let item = placed.item;
        let [now] = self.pieces_of(item) else {
            return false;
        };
        now.id == item.id
            && self.start_after(&item.id) == Some(self.start_before(item))
            && is_timed_alike(item, now)
    }

    /// Whether the item as it is now has another speed and plays the same media the same way.
    pub fn is_speed_changed(&self, item: &Item, now: &Item) -> bool {
        now.id == item.id
            && now.media == item.media
            && is_reversed(now) == is_reversed(item)
            && has_same_ramp(now, item)
            && speed_of(now) != speed_of(item)
    }

    /// Whether only its in point changed: other content plays between the same edges.
    pub fn is_slipped(&self, item: &Item, now: &Item) -> bool {
        now.id == item.id
            && in_frame(now) != in_frame(item)
            && now.duration == item.duration
            && self.start_after(&now.id) == Some(self.start_before(item))
            && speed_of(now) == speed_of(item)
            && now.media == item.media
            && shows_by_in_point(self.before, item)
            && shows_by_in_point(&self.after, now)
    }
}

/// Where the items start. An item that lost its place, on a track that is no longer the main one,
/// starts nowhere: NaN, which mates that follow it get too, as in the TypeScript app.
pub fn starts(project: &Project) -> HashMap<Id, Frame> {
    let mut starts: HashMap<_, _> = resolve_starts(&project.tracks)
        .into_iter()
        .map(|(id, start)| (id.to_owned(), start))
        .collect();
    let others = project.tracks.iter().filter(|track| !track.is_main());
    for item in others.flat_map(|track| &track.items) {
        if item.start.is_none() {
            starts.insert(item.id.clone(), f64::NAN);
        }
    }
    starts
}

/// The item that an item was cut from, through every split. Ops that name an item as its own piece
/// have no answer.
fn origin_of(id: &str, cut_from: &HashMap<&str, &str>) -> Result<Id, EditError> {
    let mut origin = id;
    for _ in 0..=cut_from.len() {
        match cut_from.get(origin) {
            Some(parent) => origin = parent,
            None => return Ok(origin.to_owned()),
        }
    }
    Err(EditError::new(format!("\"{id}\" is split from itself")))
}

pub fn speed_of(item: &Item) -> f64 {
    item.speed.unwrap_or(1.0)
}

pub fn in_frame(item: &Item) -> Frame {
    item.in_frame.unwrap_or(0.0)
}

pub fn is_reversed(item: &Item) -> bool {
    item.reverse == Some(true)
}

pub fn is_ramped(item: &Item) -> bool {
    item.speed_keys
        .as_ref()
        .is_some_and(|keys| !keys.is_empty())
}

pub fn has_same_ramp(one: &Item, other: &Item) -> bool {
    let text = |item: &Item| {
        let keys = item.speed_keys.as_ref();
        keys.map(|keys| json::stringify(&keys.to_value()))
    };
    text(one) == text(other)
}

fn is_timed_alike(one: &Item, other: &Item) -> bool {
    in_frame(one) == in_frame(other)
        && one.duration == other.duration
        && speed_of(one) == speed_of(other)
        && one.media == other.media
        && is_reversed(one) == is_reversed(other)
        && (one.loops == Some(true)) == (other.loops == Some(true))
        && has_same_ramp(one, other)
}

/// Whether an item plays its media forwards at one speed, so that its in point says what it shows.
pub fn shows_by_in_point(project: &Project, item: &Item) -> bool {
    let Some(id) = &item.media else { return false };
    let media = project.media.iter().find(|media| media.id == *id);
    let is_still = media.is_some_and(|media| media.kind == MediaKind::Image);
    !is_still && !is_reversed(item) && !is_ramped(item)
}
