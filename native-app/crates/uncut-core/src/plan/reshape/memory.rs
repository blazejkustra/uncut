//! What items were before the film got another shape. An item that nobody changed since takes its
//! next shape from there, and the way back is exact.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_compat::json;
use uncut_model::{Canvas, Id, Item, JsonField as _, MadeFor, Object, Op, UpdateItem};

use super::stage::Stage;
use super::{TextRuler, reshaped};
use crate::clip_box::Size;

const FIELD: &str = "madeFor";

/// FNV-1a, which stays the same in every version of the app.
fn print_of(value: &serde_json::Value) -> String {
    let bytes = json::stringify(value).into_bytes().into_iter();
    let print = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |print, byte| {
        (print ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{print:016x}")
}

/// An item as it was made, and the size of the canvas that it was made for.
pub(super) struct Origin {
    pub item: Item,
    pub size: Size,
}

fn fields_of(item: &Item) -> Object {
    let mut fields = item.to_value().as_object().cloned().unwrap_or_default();
    fields.shift_remove(FIELD);
    fields
}

/// These fields of an item, in the order of `names`.
fn some_of<'a>(fields: &Object, names: impl Iterator<Item = &'a String>) -> Object {
    let value = |name: &String| fields.get(name).cloned().unwrap_or_default();
    names.map(|name| (name.clone(), value(name))).collect()
}

/// The item as it was made. None when it was changed since.
fn origin_of(item: &Item) -> Option<(&MadeFor, Item)> {
    let made = item.made_for.as_ref()?;
    let mut fields = fields_of(item);
    let now = some_of(&fields, made.was.keys());
    if print_of(&now.to_value()) != made.got {
        return None;
    }
    for (name, value) in &made.was {
        match value.is_null() {
            true => fields.shift_remove(name),
            false => fields.insert(name.clone(), value.clone()),
        };
    }
    Some((made, Item::from_value(fields.to_value()).ok()?))
}

/// The item and the size of the canvas that it was made for. None when it was changed since.
pub(super) fn made_as(item: &Item) -> Option<Origin> {
    let (made, item) = origin_of(item)?;
    let size = Size {
        width: made.width,
        height: made.height,
    };
    Some(Origin { item, size })
}

/// Changes an item that a new shape of the canvas has fitted already, or didn't have to. It then
/// remembers where it comes from.
pub(super) fn reframed(own: &Item, set: Object, origin: &Origin, now: &Canvas) -> Option<Op> {
    let had = fields_of(own);
    let mut gets = had.clone();
    for (name, value) in set {
        match value.is_null() {
            true => gets.shift_remove(&name),
            false => gets.insert(name, value),
        };
    }
    let gets = fields_of(&Item::from_value(gets.to_value()).ok()?);
    let mut set = some_of(&gets, others_in(&had, &gets).into_iter());
    let made = fields_of(&origin.item);
    let was = some_of(&made, others_in(&made, &gets).into_iter());
    let size = origin.size;
    let made_for =
        (!was.is_empty() && (size.width, size.height) != (now.width, now.height)).then(|| {
            let got = print_of(&some_of(&gets, was.keys()).to_value());
            MadeFor::new(size.width, size.height, was, got)
        });
    if made_for != own.made_for {
        let made_for = made_for.map(|made_for| made_for.to_value());
        set.insert(FIELD.into(), made_for.unwrap_or_default());
    }
    (!set.is_empty()).then(|| UpdateItem::new(own.id.clone(), set).into())
}

/// The names of the fields that differ.
fn others_in<'a>(one: &'a Object, other: &'a Object) -> Vec<&'a String> {
    let names: HashSet<&String> = one.keys().chain(other.keys()).collect();
    let differs = |name: &&String| one.get(*name) != other.get(*name);
    let mut names: Vec<&String> = names.into_iter().filter(differs).collect();
    names.sort();
    names
}

fn is_size_of(made: &MadeFor, canvas: &Canvas) -> bool {
    (made.width, made.height) == (canvas.width, canvas.height)
}

/// The fields that an item gets in place of its own, with what it was before all of it.
fn remembering(own: &Item, wanted: &Item, from: &Canvas, next: &Canvas) -> Option<Op> {
    let (had, gets) = (fields_of(own), fields_of(wanted));
    let names = others_in(&had, &gets);
    let mut set = some_of(&gets, names.iter().copied());
    let origin = origin_of(own);
    let (from, mut was) = match &origin {
        Some((made, _)) => ((made.width, made.height), made.was.clone()),
        None => ((from.width, from.height), Object::new()),
    };
    for (name, value) in some_of(&had, names.into_iter()) {
        was.entry(name).or_insert(value);
    }
    let is_back = from == (next.width, next.height);
    if is_back || was.is_empty() {
        if own.made_for.is_some() {
            set.insert(FIELD.into(), serde_json::Value::Null);
        }
    } else {
        let got = print_of(&some_of(&gets, was.keys()).to_value());
        let made = MadeFor::new(from.0, from.1, was, got);
        set.insert(FIELD.into(), made.to_value());
    }
    (!set.is_empty()).then(|| UpdateItem::new(own.id.clone(), set).into())
}

/// The items as they were made for another canvas, in their new shape.
fn from_origins(
    stage: &Stage,
    made_for: &MadeFor,
    next: &Canvas,
    ruler: &mut dyn TextRuler,
) -> Vec<Arc<Item>> {
    let mut project = (*stage.project).clone();
    project.canvas = Canvas {
        width: made_for.width,
        height: made_for.height,
        ..project.canvas
    };
    let mut ids: HashSet<Id> = HashSet::new();
    for track in &mut project.tracks {
        for item in &mut Arc::make_mut(track).items {
            let origin = origin_of(item).filter(|(made, _)| is_size_of(made, &project.canvas));
            if let Some((_, origin)) = origin {
                ids.insert(origin.id.clone());
                *item = Arc::new(origin);
            }
        }
    }
    let project = Arc::new(project);
    let made = match is_size_of(made_for, next) {
        true => project,
        false => {
            let from = Stage::new(project);
            let ops = reshaped(&from, next, ruler);
            from.after(&ops).unwrap_or(from.project)
        }
    };
    let items = made.tracks.iter().flat_map(|track| &track.items);
    items.filter(|it| ids.contains(&it.id)).cloned().collect()
}

/// The canvas and everything on these tracks, which remembers what it was.
pub(super) fn resized(stage: &Stage, next: &Canvas, ruler: &mut dyn TextRuler) -> Vec<Op> {
    let ops = reshaped(stage, next, ruler);
    let Some(made) = stage.after(&ops) else {
        return ops;
    };
    let items = stage.clips.iter().map(|clip| &clip.item);
    let mut sizes: Vec<&MadeFor> = Vec::new();
    for (made, _) in items.clone().filter_map(|item| origin_of(item)) {
        if !sizes
            .iter()
            .any(|it| (it.width, it.height) == (made.width, made.height))
        {
            sizes.push(made);
        }
    }
    let mut wanted: Vec<Arc<Item>> = Vec::new();
    for size in sizes {
        wanted.extend(from_origins(stage, size, next, ruler));
    }
    let made = made.tracks.iter().flat_map(|track| &track.items);
    wanted.extend(made.cloned());
    let canvas = &stage.project.canvas;
    let changed = items.filter_map(|own| {
        let wanted = wanted.iter().find(|it| it.id == own.id)?;
        remembering(own, wanted, canvas, next)
    });
    let of_the_film = ops.iter().filter(|op| !matches!(op, Op::UpdateItem(_)));
    of_the_film.cloned().chain(changed).collect()
}
