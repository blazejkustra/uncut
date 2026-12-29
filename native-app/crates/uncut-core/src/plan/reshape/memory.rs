//! What items were before the film got another shape. An item that nobody changed since takes its
//! next shape from there, and the way back is exact. Of a changed one, all that is still as it was
//! given comes back.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uncut_compat::json;
use uncut_model::{Canvas, Id, Item, JsonField as _, MadeFor, Object, Op, UpdateItem};

use super::mended::mended;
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

/// Whether an item still has all that it got in a new shape.
fn is_unchanged(item: &Item, made: &MadeFor) -> bool {
    let now = some_of(&fields_of(item), made.was.keys());
    print_of(&now.to_value()) == made.got
}

/// The item as it was made. None when it was changed since.
fn origin_of(item: &Item) -> Option<(&MadeFor, Item)> {
    let made = item.made_for.as_ref()?;
    is_unchanged(item, made).then_some(())?;
    Some((made, with_fields(item, &made.was)?))
}

/// The item with these fields in place of its own. Null takes one away.
pub(super) fn with_fields(item: &Item, others: &Object) -> Option<Item> {
    let mut fields = fields_of(item);
    for (name, value) in others {
        match value.is_null() {
            true => fields.shift_remove(name),
            false => fields.insert(name.clone(), value.clone()),
        };
    }
    Item::from_value(fields.to_value()).ok()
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
    let made_for = (!was.is_empty() && (size.width, size.height) != (now.width, now.height))
        .then(|| made_for(size, was, &gets));
    if made_for != own.made_for {
        let made_for = made_for.map(|made_for| made_for.to_value());
        set.insert(FIELD.into(), made_for.unwrap_or_default());
    }
    (!set.is_empty()).then(|| UpdateItem::new(own.id.clone(), set).into())
}

fn made_for(size: Size, was: Object, gets: &Object) -> MadeFor {
    let gave = some_of(gets, was.keys());
    let got = print_of(&gave.to_value());
    MadeFor {
        gave: Some(gave),
        ..MadeFor::new(size.width, size.height, was, got)
    }
}

/// The names of the fields that differ.
fn others_in<'a>(one: &'a Object, other: &'a Object) -> Vec<&'a String> {
    let names: HashSet<&String> = one.keys().chain(other.keys()).collect();
    let differs = |name: &&String| one.get(*name) != other.get(*name);
    let mut names: Vec<&String> = names.into_iter().filter(differs).collect();
    names.sort();
    names
}

fn canvas_of(size: Size, now: &Canvas) -> Canvas {
    Canvas {
        width: size.width,
        height: size.height,
        ..now.clone()
    }
}

/// The items of a timeline as they were made for other canvases.
struct Origins {
    exact: HashMap<Id, Origin>,
    /// Of those that were changed since.
    mended: HashMap<Id, Origin>,
}

impl Origins {
    fn of(stage: &Stage, ruler: &mut dyn TextRuler) -> Self {
        let items = stage.clips.iter().map(|clip| &clip.item);
        let exact = items.clone();
        let exact = exact.filter_map(|item| Some((item.id.clone(), made_as(item)?)));
        let changed: Vec<(&Item, &MadeFor)> = items
            .filter_map(|item| Some((&**item, item.made_for.as_ref()?)))
            .filter(|(item, made)| !is_unchanged(item, made) && made.gave.is_some())
            .collect();
        let mut mended_ones = HashMap::new();
        for size in sizes_of(changed.iter().map(|(_, made)| *made)) {
            let canvas = canvas_of(size, &stage.project.canvas);
            let ops = reshaped(stage, &canvas, ruler);
            let Some(back) = stage.after(&ops) else {
                continue;
            };
            let back: Vec<&Arc<Item>> = back.tracks.iter().flat_map(|it| &it.items).collect();
            let own = changed.iter().filter(|(_, made)| is_made_for(made, size));
            mended_ones.extend(own.filter_map(|(item, made)| {
                let back = back.iter().find(|back| back.id == item.id)?;
                let item = mended(stage, item, made, (back, &canvas))?;
                Some((item.id.clone(), Origin { item, size }))
            }));
        }
        Self {
            exact: exact.collect(),
            mended: mended_ones,
        }
    }

    fn all(&self) -> impl Iterator<Item = &Origin> {
        self.exact.values().chain(self.mended.values())
    }
}

fn is_made_for(made: &MadeFor, size: Size) -> bool {
    (made.width, made.height) == (size.width, size.height)
}

fn sizes_of<'a>(made: impl Iterator<Item = &'a MadeFor>) -> Vec<Size> {
    let mut sizes: Vec<Size> = Vec::new();
    for made in made {
        if !sizes.iter().any(|size| is_made_for(made, *size)) {
            sizes.push(Size {
                width: made.width,
                height: made.height,
            });
        }
    }
    sizes
}

/// The fields that an item gets in place of its own, with what it was before all of it.
fn remembering(
    own: &Item,
    wanted: &Item,
    origins: &Origins,
    from: &Canvas,
    next: &Canvas,
) -> Option<Op> {
    if let Some(origin) = origins.mended.get(&own.id) {
        let set = some_of(
            &fields_of(wanted),
            others_in(&fields_of(own), &fields_of(wanted)).into_iter(),
        );
        return reframed(own, set, origin, next);
    }
    let (had, gets) = (fields_of(own), fields_of(wanted));
    let names = others_in(&had, &gets);
    let mut set = some_of(&gets, names.iter().copied());
    let (size, mut was) = match origins.exact.get(&own.id) {
        Some(origin) => {
            let made = own.made_for.as_ref();
            (
                origin.size,
                made.map(|it| it.was.clone()).unwrap_or_default(),
            )
        }
        None => (Size::of_canvas(from), Object::new()),
    };
    for (name, value) in some_of(&had, names.into_iter()) {
        was.entry(name).or_insert(value);
    }
    if size == Size::of_canvas(next) || was.is_empty() {
        if own.made_for.is_some() {
            set.insert(FIELD.into(), serde_json::Value::Null);
        }
    } else {
        set.insert(FIELD.into(), made_for(size, was, &gets).to_value());
    }
    (!set.is_empty()).then(|| UpdateItem::new(own.id.clone(), set).into())
}

/// The items as they were made for another canvas, in their new shape.
fn from_origins(
    stage: &Stage,
    origins: &Origins,
    size: Size,
    next: &Canvas,
    ruler: &mut dyn TextRuler,
) -> Vec<Arc<Item>> {
    let own: HashMap<&str, &Item> = origins
        .all()
        .filter(|origin| origin.size == size)
        .map(|origin| (origin.item.id.as_str(), &origin.item))
        .collect();
    let mut project = (*stage.project).clone();
    project.canvas = canvas_of(size, &project.canvas);
    for track in &mut project.tracks {
        for item in &mut Arc::make_mut(track).items {
            if let Some(origin) = own.get(item.id.as_str()) {
                *item = Arc::new((*origin).clone());
            }
        }
    }
    let project = Arc::new(project);
    let made = match size == Size::of_canvas(next) {
        true => project,
        false => {
            let from = Stage::new(project);
            let ops = reshaped(&from, next, ruler);
            from.after(&ops).unwrap_or(from.project)
        }
    };
    let items = made.tracks.iter().flat_map(|track| &track.items);
    let items = items.filter(|it| own.contains_key(it.id.as_str()));
    items.cloned().collect()
}

/// The canvas and everything on these tracks, which remembers what it was.
pub(super) fn resized(stage: &Stage, next: &Canvas, ruler: &mut dyn TextRuler) -> Vec<Op> {
    let ops = reshaped(stage, next, ruler);
    let Some(made) = stage.after(&ops) else {
        return ops;
    };
    let origins = Origins::of(stage, ruler);
    let items = stage.clips.iter().map(|clip| &clip.item);
    let mut sizes: Vec<Size> = Vec::new();
    for item in items.clone() {
        let origin = origins.exact.get(&item.id);
        let origin = origin.or_else(|| origins.mended.get(&item.id));
        if let Some(size) = origin
            .map(|it| it.size)
            .filter(|size| !sizes.contains(size))
        {
            sizes.push(size);
        }
    }
    let mut wanted: Vec<Arc<Item>> = Vec::new();
    for size in sizes {
        wanted.extend(from_origins(stage, &origins, size, next, ruler));
    }
    let made = made.tracks.iter().flat_map(|track| &track.items);
    wanted.extend(made.cloned());
    let canvas = &stage.project.canvas;
    let changed = items.filter_map(|own| {
        let wanted = wanted.iter().find(|it| it.id == own.id)?;
        remembering(own, wanted, &origins, canvas, next)
    });
    let of_the_film = ops.iter().filter(|op| !matches!(op, Op::UpdateItem(_)));
    of_the_film.cloned().chain(changed).collect()
}
