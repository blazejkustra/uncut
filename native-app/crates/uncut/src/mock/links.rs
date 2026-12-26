//! What an edit does to a linked item, its mate gets too. The service layer has the full rules;
//! this covers one picture with its sound.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::json;
use uncut_core::{Actor, Base, EditError, Timeline, apply_edit};
use uncut_model::{
    DeleteItem, Id, Item, Modules, MoveItem, Object, Op, Project, SplitItem, TrimItem, UpdateItem,
};

struct Placed {
    start: f64,
    item: Arc<Item>,
    is_main: bool,
}

type Places = HashMap<Id, Placed>;

pub fn edit(
    project: &Arc<Project>,
    ops: &[Op],
    modules: &Modules,
) -> Result<Arc<Project>, EditError> {
    let apply = |project: &Arc<Project>, ops: &[Op]| {
        apply_edit(Base::Project(project), ops, Actor::User, modules)
    };
    let before = places(project);
    let (later, first): (Vec<Op>, Vec<Op>) = ops
        .iter()
        .cloned()
        .partition(|op| lands_beside_main(project, op));
    let after = apply(project, &with_mates(&before, &first))?;
    let follow = moved_along(&before, &places(&after), &set_apart(ops));
    let last = [follow, later].concat();
    match last.is_empty() {
        true => Ok(after),
        false => apply(&after, &last),
    }
}

/// New items of the other tracks may need the room that linked items leave as they follow.
fn lands_beside_main(project: &Project, op: &Op) -> bool {
    let main = project.main_track().map(|track| &track.id);
    matches!(op, Op::InsertItem(op) if Some(&op.track) != main)
}

fn places(project: &Arc<Project>) -> Places {
    let timeline = Timeline::new(project);
    let mut places = Places::new();
    for (index, track) in project.tracks.iter().enumerate() {
        let starts = timeline.layout().starts(index);
        for (item, start) in track.items.iter().zip(starts) {
            let placed = Placed {
                start: *start,
                item: item.clone(),
                is_main: track.is_main(),
            };
            places.insert(item.id.clone(), placed);
        }
    }
    places
}

fn mates<'a>(places: &'a Places, id: &'a str) -> impl Iterator<Item = &'a Placed> {
    let link = places.get(id).and_then(|placed| placed.item.link.as_ref());
    places.values().filter(move |other| {
        link.is_some() && other.item.link.as_ref() == link && other.item.id != id
    })
}

fn set_apart(ops: &[Op]) -> HashSet<Id> {
    let alone = ops.iter().filter_map(|op| match op {
        Op::MoveItem(op) if op.solo == Some(true) => Some(&op.item),
        Op::TrimItem(op) if op.solo == Some(true) => Some(&op.item),
        Op::SplitItem(op) if op.solo == Some(true) => Some(&op.item),
        Op::UpdateItem(op) if op.solo == Some(true) || op.set.contains_key("link") => {
            Some(&op.item)
        }
        _ => None,
    });
    alone.cloned().collect()
}

fn with_mates(before: &Places, ops: &[Op]) -> Vec<Op> {
    let mut all = ops.to_vec();
    let named: HashSet<&str> = ops.iter().filter_map(item_of).collect();
    for op in ops {
        let Some(id) = item_of(op) else { continue };
        let Some(own) = before.get(id) else { continue };
        for mate in mates(before, id).filter(|mate| !named.contains(mate.item.id.as_str())) {
            all.extend(for_mate(op, own, mate));
        }
    }
    all
}

fn item_of(op: &Op) -> Option<&str> {
    match op {
        Op::TrimItem(op) => Some(&op.item),
        Op::SplitItem(op) => Some(&op.item),
        Op::DeleteItem(op) => Some(&op.item),
        _ => None,
    }
}

fn for_mate(op: &Op, own: &Placed, mate: &Placed) -> Vec<Op> {
    let id = mate.item.id.clone();
    match op {
        Op::DeleteItem(_) => vec![DeleteItem::new(id).into()],
        Op::TrimItem(op) if op.solo != Some(true) => {
            vec![TrimItem::new(id, op.edge, op.frames).into()]
        }
        Op::SplitItem(op) if op.solo != Some(true) => {
            let at = own.start + op.at - mate.start;
            if at <= 0.0 || at >= mate.item.duration {
                return Vec::new();
            }
            let new = format!("{}-{}", id, op.new_id);
            let link = format!("link-{}", op.new_id);
            vec![
                SplitItem::new(id, at, new.clone()).into(),
                set_link(&op.new_id, &link),
                set_link(&new, &link),
            ]
        }
        _ => Vec::new(),
    }
}

fn set_link(id: &str, link: &str) -> Op {
    let set = Object::from_iter([("link".to_string(), json!(link))]);
    UpdateItem::new(id.to_string(), set).into()
}

/// The sounds of clips that an edit pushed along the main track, or the user moved.
fn moved_along(before: &Places, after: &Places, alone: &HashSet<Id>) -> Vec<Op> {
    let mut ops = Vec::new();
    for (id, now) in after {
        let Some(old) = before.get(id).filter(|_| !alone.contains(id)) else {
            continue;
        };
        let by = now.start - old.start;
        if by == 0.0 || now.item.in_frame != old.item.in_frame {
            continue;
        }
        for mate in mates(after, id).filter(|mate| !mate.is_main) {
            let stayed = before
                .get(&mate.item.id)
                .is_some_and(|old| old.start == mate.start);
            if stayed && !alone.contains(&mate.item.id) {
                let mut op = MoveItem::new(mate.item.id.clone());
                op.start = Some((mate.start + by).max(0.0));
                ops.push(op.into());
            }
        }
    }
    ops
}
