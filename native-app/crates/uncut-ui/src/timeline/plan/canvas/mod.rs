//! A new shape of the canvas, with what lies on it moved and scaled along.

mod rest;
mod shots;
mod side;
mod words;

use std::sync::Arc;

use uncut_core::Timeline;
use uncut_model::{
    Canvas, EditSequence, Id, Item, JsonField as _, Object, Op, Section, SectionState, UpdateItem,
    UpdateTrack, sequence_timeline,
};

use self::rest::{boxes_of, sized};
use self::shots::refilled;
use self::side::Change;
use self::words::with_words;
use super::super::board::{Board, Clip};
use super::Plan;
use super::item::{one, set_project};

pub const SIDES: (f64, f64) = (16.0, 8192.0);

/// A side of the canvas is even, as video files want it.
pub fn canvas_side(side: f64) -> f64 {
    ((side / 2.0).round() * 2.0).clamp(SIDES.0, SIDES.1)
}

fn changed(clip: &Clip, mut set: Object) -> Option<Op> {
    let now = clip.item.to_value();
    set.retain(|key, value| now.get(key) != Some(value));
    (!set.is_empty()).then(|| UpdateItem::new(clip.item.id.clone(), set).into())
}

/// The canvas and everything on the tracks of this board.
fn resized(board: &Board, next: &Canvas) -> Plan {
    let project = &board.project;
    let summary = format!("Canvas {} × {}", next.width, next.height);
    let mut plan = set_project(project, one("canvas", next.to_value()), summary);
    let change = Change::new(&project.canvas, next, project.theme.as_ref());
    let clips = board.clips().map(|(_, clip)| clip);
    let shots = clips.map(|clip| (clip, refilled(board, clip, change)));
    let (filling, others): (Vec<_>, Vec<_>) = shots.partition(|(_, shot)| shot.is_some());
    let filling = filling.into_iter();
    plan.ops
        .extend(filling.filter_map(|(clip, set)| changed(clip, set?)));
    let boxes = boxes_of(board, change, others.into_iter().map(|(clip, _)| clip));
    plan.ops.extend(boxes.iter().filter_map(|it| {
        let mut set = it.fields(change);
        set.extend(sized(&it.clip.item, next));
        changed(it.clip, set)
    }));
    with_words(board, plan, change, next)
}

/// What is inside of the sequences that play in the project.
fn resized_sequences(board: &Board, next: &Canvas) -> Vec<Op> {
    let project = &board.project;
    let sequences = project.sequences.iter().flatten();
    let changed = sequences.filter_map(|sequence| {
        let inside = Arc::new(sequence_timeline(project, sequence));
        let inside = Board::new(&Timeline::new(&inside));
        let mut ops = unlocked(&inside, resized(&inside, next).ops);
        ops.retain(|op| !matches!(op, Op::UpdateProject(_)));
        (!ops.is_empty()).then(|| EditSequence::new(sequence.id.clone(), ops).into())
    });
    changed.collect()
}

fn lock(is_on: bool) -> Object {
    one("locked", is_on)
}

/// The same ops, with the locks of what they change taken off before and put back after.
fn unlocked(board: &Board, ops: Vec<Op>) -> Vec<Op> {
    let is_changed = |id: &Id| {
        let mut ops = ops.iter();
        ops.any(|op| matches!(op, Op::UpdateItem(it) if it.item == *id))
    };
    let has_changed = |items: &[Arc<Item>]| items.iter().any(|it| is_changed(&it.id));
    let tracks = &board.project.tracks;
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
    let all: Vec<Op> = before.chain(ops.iter().cloned()).chain(after).collect();
    all
}

/// What lies on the canvas goes along with its new shape: what filled it still does, and the rest is
/// as easy to read as it was. Unless every place is to stay.
pub fn resize_canvas(board: &Board, (width, height): (f64, f64), keeps_places: bool) -> Plan {
    let project = &board.project;
    let now = &project.canvas;
    let next = Canvas {
        width: canvas_side(width),
        height: canvas_side(height),
        ..now.clone()
    };
    if (next.width, next.height) == (now.width, now.height) {
        return Plan::default();
    }
    if keeps_places {
        let summary = format!("Canvas {} × {}", next.width, next.height);
        return set_project(project, one("canvas", next.to_value()), summary);
    }
    let mut plan = resized(board, &next);
    plan.ops.extend(resized_sequences(board, &next));
    plan.ops = unlocked(board, plan.ops);
    plan
}

/// The same for a new copy, which starts without the locks on sections of the project.
pub fn resize_copy(board: &Board, size: (f64, f64), keeps_places: bool) -> Plan {
    let mut plan = resize_canvas(board, size, keeps_places);
    let sections = board.project.sections.as_deref().unwrap_or_default();
    let is_open = |section: &&Section| section.state != SectionState::Locked;
    let open: Vec<Section> = sections.iter().filter(is_open).cloned().collect();
    if plan.ops.is_empty() || open.len() == sections.len() {
        return plan;
    }
    let unlocked = set_project(&board.project, one("sections", open.to_value()), "");
    plan.ops.splice(0..0, unlocked.ops);
    plan
}

#[cfg(test)]
mod tests;
