//! A new shape of the canvas, with what lies on it moved and scaled along.

mod memory;
mod mended;
mod people;
mod rest;
mod shots;
mod side;
mod stage;
mod words;

use std::sync::Arc;

use uncut_model::{
    Canvas, EditSequence, Id, Item, JsonField as _, Object, Op, Project, Section, SectionState,
    UpdateItem, UpdateProject, UpdateTrack, sequence_timeline,
};

use self::memory::resized;
pub use self::people::{Footage as PeopleFootage, cuts_sides, keep_people, people_to_find};
use self::rest::{boxes_of, sized};
use self::shots::refilled;
use self::side::Change;
use self::stage::{Clip, Stage};
use self::words::with_words;
use super::Plan;
use crate::Timeline;
use crate::clip_box::{Rect, Size};

pub const SIDES: (f64, f64) = (16.0, 8192.0);

/// The shapes that a film is made in, with the size of each.
pub const FORMATS: [(&str, f64, f64); 4] = [
    ("16:9", 1920.0, 1080.0),
    ("9:16", 1080.0, 1920.0),
    ("1:1", 1080.0, 1080.0),
    ("4:5", 1080.0, 1350.0),
];

/// Knows the fonts: how large a text is when it is laid out.
pub trait TextRuler {
    /// The box of an item that shows at the frame.
    fn area(&mut self, timeline: &Timeline, frame: f64, id: &str) -> Option<Rect>;

    /// A smaller size for a text with a word that goes on in the next line.
    fn whole_words_size(&mut self, timeline: &Timeline, id: &str) -> Option<f64>;
}

/// The size a film gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NewSize {
    pub width: f64,
    pub height: f64,
    /// Only the canvas changes.
    pub keeps_places: bool,
}

impl NewSize {
    fn canvas(self, now: &Canvas) -> Canvas {
        Canvas {
            width: canvas_side(self.width),
            height: canvas_side(self.height),
            ..now.clone()
        }
    }
}

/// A side of the canvas is even, as video files want it.
fn canvas_side(side: f64) -> f64 {
    ((side / 2.0).round() * 2.0).clamp(SIDES.0, SIDES.1)
}

fn one(key: &str, value: impl Into<serde_json::Value>) -> Object {
    Object::from_iter([(key.to_string(), value.into())])
}

fn changed(clip: &Clip, mut set: Object) -> Option<Op> {
    let now = clip.item.to_value();
    set.retain(|key, value| now.get(key) != Some(value));
    (!set.is_empty()).then(|| UpdateItem::new(clip.item.id.clone(), set).into())
}

/// The canvas and everything on these tracks.
fn reshaped(stage: &Stage, next: &Canvas, ruler: &mut dyn TextRuler) -> Vec<Op> {
    let project = &stage.project;
    let mut ops = vec![UpdateProject::new(one("canvas", next.to_value())).into()];
    let change = Change::new(&project.canvas, next, project.theme.as_ref());
    let shots = stage.clips.iter();
    let shots = shots.map(|clip| (clip, refilled(stage, clip, change)));
    let (filling, others): (Vec<_>, Vec<_>) = shots.partition(|(_, shot)| shot.is_some());
    let filling = filling.into_iter();
    ops.extend(filling.filter_map(|(clip, set)| changed(clip, set?)));
    let boxes = boxes_of(stage, change, others.into_iter().map(|(clip, _)| clip));
    ops.extend(boxes.iter().filter_map(|it| {
        let mut set = it.fields(change);
        set.extend(sized(&it.clip.item, &project.canvas, next));
        changed(it.clip, set)
    }));
    with_words(stage, ops, change, next, ruler)
}

/// What is inside of the sequences that play in the project.
fn resized_sequences(project: &Arc<Project>, next: &Canvas, ruler: &mut dyn TextRuler) -> Vec<Op> {
    let sequences = project.sequences.iter().flatten();
    let changed = sequences.filter_map(|sequence| {
        let inside = Arc::new(sequence_timeline(project, sequence));
        let stage = Stage::new(inside);
        let mut ops = unlocked(&stage.project, resized(&stage, next, ruler));
        ops.retain(|op| !matches!(op, Op::UpdateProject(_)));
        (!ops.is_empty()).then(|| EditSequence::new(sequence.id.clone(), ops).into())
    });
    changed.collect()
}

/// Smaller sizes for the texts that have a word that goes on in the next line.
pub fn whole_words<'a>(
    made: &Timeline,
    texts: impl IntoIterator<Item = &'a str>,
    ruler: &mut dyn TextRuler,
) -> Vec<Op> {
    let smaller = texts.into_iter().filter_map(|id| {
        let size = ruler.whole_words_size(made, id)?;
        let mut items = made.project().tracks.iter().flat_map(|track| &track.items);
        let item = items.find(|item| item.id == *id)?;
        let mut style = item.style.clone().unwrap_or_default();
        style.insert("size".to_string(), size.to_value());
        Some(UpdateItem::new(id.to_owned(), one("style", style)).into())
    });
    smaller.collect()
}

fn lock(is_on: bool) -> Object {
    one("locked", is_on)
}

/// The same ops, with the locks of what they change taken off before and put back after.
fn unlocked(project: &Project, ops: Vec<Op>) -> Vec<Op> {
    let is_changed = |id: &Id| {
        let mut ops = ops.iter();
        ops.any(|op| matches!(op, Op::UpdateItem(it) if it.item == *id))
    };
    let has_changed = |items: &[Arc<Item>]| items.iter().any(|it| is_changed(&it.id));
    let tracks = &project.tracks;
    let locked = tracks.iter().filter(|it| it.locked == Some(true));
    let locked = locked.filter(|it| has_changed(&it.items));
    let tracks_to = |is_on: bool| {
        let ids = locked.clone().map(|it| it.id.clone());
        ids.map(move |id| Op::from(UpdateTrack::new(id, lock(is_on))))
    };
    let items = tracks.iter().flat_map(|it| &it.items);
    let items = items.filter(|it| it.locked == Some(true) && is_changed(&it.id));
    let items_to = |is_on: bool| {
        let ids = items.clone().map(|it| it.id.clone());
        ids.map(move |id| Op::from(UpdateItem::new(id, lock(is_on))))
    };
    let before = tracks_to(false).chain(items_to(false));
    let after = items_to(true).chain(tracks_to(true));
    let mut all: Vec<Op> = before.collect();
    all.extend(ops.iter().cloned());
    all.extend(after);
    all
}

/// What lies on the canvas goes along with its new shape: what filled it still does, and the rest is
/// as easy to read as it was. Unless every place is to stay.
pub fn resize_canvas(project: &Arc<Project>, size: NewSize, ruler: &mut dyn TextRuler) -> Plan {
    let now = &project.canvas;
    let next = size.canvas(now);
    if (next.width, next.height) == (now.width, now.height) {
        return Plan::default();
    }
    let summary = format!("Canvas {} × {}", next.width, next.height);
    if size.keeps_places {
        let canvas = UpdateProject::new(one("canvas", next.to_value()));
        return Plan::new(vec![canvas.into()], summary);
    }
    let mut ops = resized(&Stage::new(Arc::clone(project)), &next, ruler);
    ops.extend(resized_sequences(project, &next, ruler));
    Plan::new(unlocked(project, ops), summary)
}

/// The same for a new copy, which starts without the locks on sections of the project.
pub fn resize_copy(project: &Arc<Project>, size: NewSize, ruler: &mut dyn TextRuler) -> Plan {
    let mut plan = resize_canvas(project, size, ruler);
    let sections = project.sections.as_deref().unwrap_or_default();
    let is_open = |section: &&Section| section.state != SectionState::Locked;
    let open: Vec<Section> = sections.iter().filter(is_open).cloned().collect();
    if plan.ops.is_empty() || open.len() == sections.len() {
        return plan;
    }
    let unlocked = UpdateProject::new(one("sections", open.to_value()));
    plan.ops.insert(0, unlocked.into());
    plan
}

/// Fits items that were made for the canvas `from` to the one of the project they are in. They
/// remember what they were.
pub(super) fn fit_items(
    project: &Project,
    from: &Canvas,
    items: &[Id],
    ruler: &mut dyn TextRuler,
) -> Vec<Op> {
    if Size::of_canvas(from) == Size::of_canvas(&project.canvas) {
        return Vec::new();
    }
    let mut alone = project.clone();
    alone.canvas = Canvas {
        width: from.width,
        height: from.height,
        ..project.canvas.clone()
    };
    for track in alone.tracks.iter_mut().filter(|track| !track.is_main()) {
        Arc::make_mut(track)
            .items
            .retain(|item| items.contains(&item.id));
    }
    let mut ops = resized(&Stage::new(Arc::new(alone)), &project.canvas, ruler);
    ops.retain(|op| matches!(op, Op::UpdateItem(it) if items.contains(&it.item)));
    unlocked(project, ops)
}
