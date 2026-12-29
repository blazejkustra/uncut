use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rustc_hash::FxHashMap;
use uncut_compat::json;
use uncut_model::timeline::{Starts, resolve_starts};
use uncut_model::{Frame, Id, Item, JsonField, MediaKind, Op, Project};

use super::{taken_ids, unique_id};
use crate::edit::EditError;
use crate::links::{Links, Placed, link_names};

/// The project before an edit, and after the ops so far.
pub struct Round<'a> {
    pub before: &'a Project,
    pub after: &'a Arc<Project>,
    before_starts: &'a Starts<'a>,
    after_starts: Starts<'a>,
    /// What each linked item before is cut into now, itself included, in time order.
    pieces: FxHashMap<&'a str, Vec<&'a Arc<Item>>>,
}

/// The ids an edit can't give to a new item or link. Gathered when it needs the first one.
pub struct Taken {
    seen: Vec<Arc<Project>>,
    ids: HashSet<Id>,
    links: Option<HashSet<String>>,
    before: Arc<Project>,
}

impl Taken {
    pub fn new(before: &Arc<Project>) -> Self {
        Self {
            seen: vec![Arc::clone(before)],
            ids: HashSet::new(),
            links: None,
            before: Arc::clone(before),
        }
    }

    /// Takes the ids of the project after more ops too.
    pub fn see(&mut self, after: &Arc<Project>) {
        self.seen.push(Arc::clone(after));
    }

    pub fn new_item(&mut self, base: &str) -> Id {
        for project in self.seen.drain(..) {
            self.ids.extend(taken_ids(&project));
        }
        unique_id(base, &mut self.ids)
    }

    pub fn new_link(&mut self) -> String {
        let links = self.links.get_or_insert_with(|| link_names(&self.before));
        unique_id("link", links)
    }
}

impl<'a> Round<'a> {
    pub fn new(
        before: &'a Project,
        before_starts: &'a Starts<'a>,
        after: &'a Arc<Project>,
        ops: &[Op],
        links: &Links<'a>,
    ) -> Result<Self, EditError> {
        let splits = ops.iter().filter_map(|op| match op {
            Op::SplitItem(op) => Some((op.new_id.as_str(), op.item.as_str())),
            _ => None,
        });
        let cut_from: HashMap<_, _> = splits.collect();
        let after_starts = starts(after);
        let mut pieces: FxHashMap<_, Vec<_>> = FxHashMap::default();
        for item in after.tracks.iter().flat_map(|track| &track.items) {
            let origin = origin_of(&item.id, &cut_from)?;
            if let Some(origin) = links.member_id(origin) {
                pieces.entry(origin).or_default().push(item);
            }
        }
        for pieces in pieces.values_mut().filter(|pieces| pieces.len() > 1) {
            let start = |item: &Arc<Item>| after_starts[item.id.as_str()];
            pieces.sort_by(|one, other| start(one).total_cmp(&start(other)));
        }
        Ok(Self {
            before,
            after,
            before_starts,
            after_starts,
            pieces,
        })
    }

    pub fn start_before(&self, item: &Item) -> Frame {
        self.before_starts[item.id.as_str()]
    }

    pub fn start_after(&self, id: &str) -> Option<Frame> {
        self.after_starts.get(id).copied()
    }

    pub fn pieces_of(&self, item: &Item) -> &[&'a Arc<Item>] {
        self.pieces.get(item.id.as_str()).map_or(&[], Vec::as_slice)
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
            && is_reversed(now) == is_reversed(item)
            && has_same_ramp(now, item)
            && !is_still(self.before, item)
    }
}

/// Where the items start. An item that lost its place, on a track that is no longer the main one,
/// starts nowhere: NaN, which mates that follow it get too, as in the TypeScript app.
pub fn starts(project: &Project) -> Starts<'_> {
    let mut starts = resolve_starts(&project.tracks);
    let others = project.tracks.iter().filter(|track| !track.is_main());
    for item in others.flat_map(|track| &track.items) {
        if item.start.is_none() {
            starts.insert(&item.id, f64::NAN);
        }
    }
    starts
}

/// The item that an item was cut from, through every split. Ops that name an item as its own piece
/// have no answer.
fn origin_of<'a>(id: &'a str, cut_from: &HashMap<&str, &'a str>) -> Result<&'a str, EditError> {
    let mut origin = id;
    for _ in 0..=cut_from.len() {
        match cut_from.get(origin) {
            Some(parent) => origin = parent,
            None => return Ok(origin),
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

pub fn is_timed_alike(one: &Item, other: &Item) -> bool {
    in_frame(one) == in_frame(other)
        && one.duration == other.duration
        && speed_of(one) == speed_of(other)
        && one.media == other.media
        && is_reversed(one) == is_reversed(other)
        && (one.loops == Some(true)) == (other.loops == Some(true))
        && (one.hold == Some(true)) == (other.hold == Some(true))
        && has_same_ramp(one, other)
}

/// Whether an item plays its media at one speed, so that its in point says what it shows. That of a
/// reversed one counts from the end of its media.
pub fn shows_by_in_point(project: &Project, item: &Item) -> bool {
    !is_still(project, item) && !is_ramped(item)
}

/// Whether an item has no time of its own to play.
fn is_still(project: &Project, item: &Item) -> bool {
    let Some(id) = &item.media else { return true };
    let media = project.media.iter().find(|media| media.id == *id);
    media.is_some_and(|media| media.kind == MediaKind::Image)
}
