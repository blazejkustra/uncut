use std::collections::HashMap;

use serde_json::Value;
use uncut_compat::number::round;
use uncut_model::{GraphicElementEdit, Item, JsonField, Object, Op, UpdateItem};

use super::edited::ink_length;
use super::found::GraphicElement;
use super::rows::element_span;
use super::{HANDLE, Span, file_moment};

const SHORTEST: f64 = 1.0;

/// Fields to set on the edit of an element, `null` to take one away. `in` and `out` are the
/// graphic's own frames.
#[derive(Clone, Debug)]
pub struct ElementChange<'a> {
    pub element: &'a GraphicElement,
    pub set: Object,
}

/// One undoable step for several elements. An edit that brings an element back to what the script
/// draws goes away.
pub fn plan_element_edits(item: &Item, changes: &[ElementChange]) -> Op {
    let mut all = item.elements.clone().unwrap_or_default();
    for change in changes {
        let key = &change.element.key;
        let next = changed(
            change,
            all.get(key)
                .cloned()
                .unwrap_or_else(GraphicElementEdit::new),
        );
        if next == GraphicElementEdit::new() {
            all.shift_remove(key);
        } else {
            all.insert(key.clone(), next);
        }
    }
    let elements = if all.is_empty() {
        Value::Null
    } else {
        let entries = all.into_iter().map(|(key, edit)| (key, edit.to_value()));
        Value::Object(entries.collect())
    };
    let mut set = Object::new();
    set.insert("elements".to_owned(), elements);
    UpdateItem::new(item.id.clone(), set).into()
}

/// The same, where an element that moves in time takes along those inside it, unless they are
/// changed too.
pub fn plan_element_changes(
    item: &Item,
    elements: &[GraphicElement],
    changes: &[ElementChange],
    fps: f64,
) -> Op {
    let is_named = |key: &str| changes.iter().any(|change| change.element.key == key);
    let mut all = changes.to_vec();
    let mut places: HashMap<&str, usize> = HashMap::new();
    for change in changes {
        for follower in followers(item, elements, change, fps) {
            let key = follower.element.key.as_str();
            if is_named(key) {
                continue;
            }
            if let Some(place) = places.get(key) {
                all[*place] = follower;
            } else {
                places.insert(key, all.len());
                all.push(follower);
            }
        }
    }
    plan_element_edits(item, &all)
}

fn changed(change: &ElementChange, had: GraphicElementEdit) -> GraphicElementEdit {
    let element = change.element;
    let [start, end] = element_span(element, Some(&had));
    let moment = |name: &str, own: f64, original: f64| match change.set.get(name) {
        None => own,
        Some(value) => value.as_f64().unwrap_or(original),
    };
    let start = moment("in", start, element.from[0]);
    let end = moment("out", end, element.from[1]);
    let mut next = had;
    for (name, value) in &change.set {
        let number = value.as_f64();
        let text = value.as_str().map(str::to_owned);
        match name.as_str() {
            "text" => next.text = text,
            "color" => next.color = text,
            "x" => next.x = number,
            "y" => next.y = number,
            "scale" => next.scale = number,
            "opacity" => next.opacity = number,
            "hidden" => next.hidden = value.as_bool(),
            _ => {}
        }
    }
    let is_moved = [start, end] != element.from;
    next.from = is_moved.then(|| element.from.to_vec());
    next.in_frame = is_moved.then_some(start);
    next.out_frame = is_moved.then(|| end.max(start + SHORTEST));
    if next.text == element.text {
        next.text = None;
    }
    let reworded = element.text.as_deref().filter(|_| next.text.is_some());
    next.source_length = reworded.map(ink_length);
    next
}

/// The elements inside one that moves, each as it now plays inside it.
fn followers<'a>(
    item: &Item,
    elements: &'a [GraphicElement],
    change: &ElementChange,
    fps: f64,
) -> Vec<ElementChange<'a>> {
    let edit_of = |key: &str| item.elements.as_ref()?.get(key);
    let element = change.element;
    let had = edit_of(&element.key);
    let before = element_span(element, had);
    let after = element_span(
        element,
        Some(&changed(
            change,
            had.cloned().unwrap_or_else(GraphicElementEdit::new),
        )),
    );
    if before == after {
        return Vec::new();
    }
    let parent_of = |key: &str| {
        let own = elements.iter().find(|element| element.key == key)?;
        own.parent.as_deref()
    };
    let is_inside = |inner: &GraphicElement| {
        let mut parent = inner.parent.as_deref();
        while let Some(key) = parent {
            if key == element.key {
                return true;
            }
            parent = parent_of(key);
        }
        false
    };
    let handle = HANDLE * fps;
    let carried = |frame: f64| {
        let own = file_moment(element.from, before, frame, handle);
        round(shown_moment(element.from, after, own, handle))
    };
    let inside = elements.iter().filter(|element| is_inside(element));
    inside
        .map(|element| {
            let [start, end] = element_span(element, edit_of(&element.key));
            let start = carried(start).max(0.0);
            let mut set = Object::new();
            set.insert("in".to_owned(), start.into());
            set.insert("out".to_owned(), carried(end).max(start + SHORTEST).into());
            ElementChange { element, set }
        })
        .collect()
}

/// Where the script's own moment shows when `file` plays over `now`.
fn shown_moment([a, b]: Span, [from, to]: Span, own: f64, handle: f64) -> f64 {
    let handle = handle.min((b - a) / 3.0);
    let span = to - from;
    if span < handle * 2.0 {
        from + ((own - a) * span) / (b - a)
    } else if own < a + handle {
        from + (own - a)
    } else if own >= b - handle {
        to - (b - own)
    } else {
        from + handle + ((own - a - handle) * (span - handle * 2.0)) / (b - a - handle * 2.0)
    }
}
