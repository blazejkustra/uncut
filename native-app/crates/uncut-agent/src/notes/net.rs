//! What changed between two projects, in words. What was done and then undone isn't there.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json;
use uncut_core::words::{describe_op, item_label, seconds};
use uncut_model::{
    AddMedia, AddTrack, DeleteMedia, Id, InsertItem, Item, ItemType, JsonField, Media, Object, Op,
    Project, Track, UpdateItem, UpdateMedia, UpdateProject, UpdateTrack,
};

/// Under an added item, a field it was given.
const SUB_LINE: &str = "\n  - ";
/// Past this many characters a list of changes names ids only.
const DETAIL_CHARS: usize = 1500;
const MOST_IDS: usize = 12;
const SOLID: &str = "component.solid";

/// The timing has lines of its own, and what an item was made for is only for the app.
const UNLISTED: [&str; 6] = ["id", "type", "start", "duration", "in", "madeFor"];
/// What the first line of an added item says already.
const SAID_WHEN_ADDED: [&str; 13] = [
    "madeFor",
    "id",
    "type",
    "start",
    "duration",
    "in",
    "media",
    "src",
    "component",
    "source",
    "words",
    "linkedTo",
    "link",
];
const OF_CAPTIONS: [&str; 7] = [
    "edits",
    "breaks",
    "mode",
    "lines",
    "hideFillers",
    "words",
    "coversMain",
];

/// One thing that is different now.
#[derive(Clone, Debug)]
pub struct Change {
    pub text: String,
    brief: Option<Brief>,
}

/// The item or media a change is counted under when there are too many to list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Brief {
    verb: &'static str,
    id: Id,
    is_media: bool,
    track: Option<Id>,
}

impl Change {
    fn plain(text: String) -> Self {
        Self { text, brief: None }
    }

    fn of_media(text: String, verb: &'static str, id: &str) -> Self {
        let brief = Brief {
            verb,
            id: id.to_string(),
            is_media: true,
            track: None,
        };
        Self {
            text,
            brief: Some(brief),
        }
    }

    fn of_item(text: String, verb: &'static str, id: &str, track: Option<&str>) -> Self {
        let brief = Brief {
            verb,
            id: id.to_string(),
            is_media: false,
            track: track.map(str::to_string),
        };
        Self {
            text,
            brief: Some(brief),
        }
    }
}

/// Without `discarded`, media that was added and whose every use is gone again.
pub fn between(before: &Project, after: &Project, discarded: &HashSet<Id>) -> Vec<Change> {
    let mut changes = project_lines(before, after);
    changes.extend(track_lines(before, after));
    changes.extend(media_lines(before, after, discarded));
    changes.extend(item_lines(before, after));
    changes
}

pub fn fits_in_full(changes: &[Change]) -> bool {
    let length = changes
        .iter()
        .map(|change| uncut_compat::text::utf16_len(&change.text) + 3);
    length.sum::<usize>() <= DETAIL_CHARS
}

pub fn listed(changes: &[Change], in_full: bool) -> Vec<String> {
    if in_full {
        return changes.iter().map(|change| change.text.clone()).collect();
    }
    let mut groups: IndexMap<(&str, bool, Option<&str>), Vec<&Brief>> = IndexMap::new();
    for brief in changes.iter().filter_map(|change| change.brief.as_ref()) {
        let key = (brief.verb, brief.is_media, brief.track.as_deref());
        let group = groups.entry(key).or_default();
        if !group.iter().any(|known| known.id == brief.id) {
            group.push(brief);
        }
    }
    let others = changes.iter().filter(|change| change.brief.is_none());
    let others = others.map(|change| change.text.clone());
    others
        .chain(groups.values().map(|group| brief_line(group)))
        .collect()
}

fn brief_line(group: &[&Brief]) -> String {
    let Brief {
        verb,
        is_media,
        track,
        ..
    } = group[0];
    let noun = match (is_media, group.len()) {
        (true, _) => "media",
        (false, 1) => "item",
        (false, _) => "items",
    };
    let place = if *verb == "Removed" { "from" } else { "on" };
    let place = track
        .as_ref()
        .map(|track| format!(" {place} track {track}"));
    let ids: Vec<_> = group
        .iter()
        .take(MOST_IDS)
        .map(|brief| brief.id.as_str())
        .collect();
    let more = match group.len().saturating_sub(MOST_IDS) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let place = place.unwrap_or_default();
    format!(
        "{verb} {} {noun}{place}: {}{more}",
        group.len(),
        ids.join(", ")
    )
}

/// The final values of the fields that differ, null for one that is gone.
fn changed_fields(before: &Value, after: &Value, skipped: &[&str]) -> Object {
    let mut set = Object::new();
    let empty = Object::new();
    let before = before.as_object().unwrap_or(&empty);
    let after = after.as_object().unwrap_or(&empty);
    for key in before.keys().chain(after.keys()) {
        if skipped.contains(&key.as_str()) || set.contains_key(key) {
            continue;
        }
        let is_same = match (before.get(key), after.get(key)) {
            (Some(before), Some(after)) => json::equal(before, after),
            _ => false,
        };
        if !is_same {
            set.insert(key.clone(), after.get(key).cloned().unwrap_or(Value::Null));
        }
    }
    set
}

fn only(key: &str, value: &Value) -> Object {
    Object::from_iter([(key.to_string(), value.clone())])
}

fn project_lines(before: &Project, after: &Project) -> Vec<Change> {
    let own_fields = |project: &Project| {
        let project = Project {
            tracks: Vec::new(),
            media: Vec::new(),
            ..project.clone()
        };
        project.to_value()
    };
    let set = changed_fields(
        &own_fields(before),
        &own_fields(after),
        &["tracks", "media"],
    );
    let line = |(key, value): (&String, &Value)| {
        let op = UpdateProject::new(only(key, value));
        Change::plain(describe_op(&op.into(), after, None))
    };
    set.iter().map(line).collect()
}

fn without_items(track: &Track) -> Object {
    let Value::Object(mut fields) = track.to_value() else {
        return Object::new();
    };
    fields.shift_remove("items");
    fields
}

/// A new track without items says nothing an agent needs.
fn track_lines(before: &Project, after: &Project) -> Vec<Change> {
    let mut lines = Vec::new();
    for track in &after.tracks {
        let Some(old) = track_of(before, &track.id) else {
            if !track.items.is_empty() {
                let op = AddTrack::new(without_items(track));
                lines.push(describe_op(&op.into(), after, None));
            }
            continue;
        };
        let (was, now) = (without_items(old).into(), without_items(track).into());
        for (key, value) in &changed_fields(&was, &now, &["id"]) {
            let op = UpdateTrack::new(track.id.clone(), only(key, value));
            lines.push(describe_op(&op.into(), after, None));
        }
    }
    let gone = before
        .tracks
        .iter()
        .filter(|old| track_of(after, &old.id).is_none());
    lines.extend(gone.map(|old| format!("Deleted track {}", old.id)));
    let order = |project: &Project, other: &Project| -> Vec<Id> {
        let kept = project
            .tracks
            .iter()
            .filter(|track| track_of(other, &track.id).is_some());
        kept.map(|track| track.id.clone()).collect()
    };
    if order(before, after) != order(after, before) {
        let ids: Vec<_> = after.tracks.iter().map(|track| track.id.as_str()).collect();
        lines.push(format!("Reordered the tracks: {}", ids.join(", ")));
    }
    lines.into_iter().map(Change::plain).collect()
}

fn track_of<'a>(project: &'a Project, id: &str) -> Option<&'a Arc<Track>> {
    project.tracks.iter().find(|track| track.id == id)
}

fn media_lines(before: &Project, after: &Project, discarded: &HashSet<Id>) -> Vec<Change> {
    let by_id = |project: &'_ Project, id: &str| -> Option<Arc<Media>> {
        project.media.iter().find(|media| media.id == id).cloned()
    };
    let object = |media: &Media| match media.to_value() {
        Value::Object(fields) => fields,
        _ => Object::new(),
    };
    let mut lines = Vec::new();
    for media in &after.media {
        let Some(old) = by_id(before, &media.id) else {
            if !discarded.contains(&media.id) {
                let op = AddMedia::new(object(media));
                let text = describe_op(&op.into(), after, None);
                lines.push(Change::of_media(text, "Added", &media.id));
            }
            continue;
        };
        let set = changed_fields(&old.to_value(), &media.to_value(), &["id"]);
        if !set.is_empty() {
            let op = UpdateMedia::new(media.id.clone(), set);
            let text = describe_op(&op.into(), after, None);
            lines.push(Change::of_media(text, "Changed", &media.id));
        }
    }
    for media in &before.media {
        if by_id(after, &media.id).is_none() {
            let op = DeleteMedia::new(media.id.clone());
            let text = describe_op(&op.into(), before, None);
            lines.push(Change::of_media(text, "Removed", &media.id));
        }
    }
    lines
}

#[derive(Clone, Copy)]
struct Placed<'a> {
    track: &'a Track,
    item: &'a Arc<Item>,
}

fn placed(project: &Project) -> IndexMap<&str, Placed<'_>> {
    let tracks = project.tracks.iter();
    let items = tracks.flat_map(|track| track.items.iter().map(move |item| Placed { track, item }));
    items
        .map(|placed| (placed.item.id.as_str(), placed))
        .collect()
}

fn item_lines(before: &Project, after: &Project) -> Vec<Change> {
    let (was, now) = (placed(before), placed(after));
    let mut lines = Vec::new();
    for (id, now) in &now {
        match was.get(id) {
            None => {
                let text = added_item(after, *now);
                lines.push(Change::of_item(text, "Added", id, Some(&now.track.id)));
            }
            Some(was) if was.track.id == now.track.id && same_item(was.item, now.item) => {}
            Some(was) => lines.extend(changed_item(after, *was, *now)),
        }
    }
    for (id, was) in &was {
        if !now.contains_key(id) {
            let track = &was.track.id;
            let text = format!("Removed {} from track {track}", item_label(before, id));
            lines.push(Change::of_item(text, "Removed", id, Some(track)));
        }
    }
    for track in after.tracks.iter().filter(|track| track.is_main()) {
        if track_of(before, &track.id).is_some_and(|old| is_reordered(old, track)) {
            let ids: Vec<_> = track.items.iter().map(|item| item.id.as_str()).collect();
            let text = format!("Reordered track {}: {}", track.id, ids.join(", "));
            lines.push(Change::plain(text));
        }
    }
    lines
}

fn same_item(a: &Arc<Item>, b: &Arc<Item>) -> bool {
    Arc::ptr_eq(a, b) || json::equal(&a.to_value(), &b.to_value())
}

fn is_reordered(before: &Track, after: &Track) -> bool {
    let shared = |track: &Track, other: &Track| -> Vec<Id> {
        let known: HashSet<_> = other.items.iter().map(|item| item.id.as_str()).collect();
        let kept = track
            .items
            .iter()
            .filter(|item| known.contains(item.id.as_str()));
        kept.map(|item| item.id.clone()).collect()
    };
    shared(before, after) != shared(after, before)
}

fn added_item(after: &Project, Placed { track, item }: Placed<'_>) -> String {
    let fps = after.canvas.fps;
    let at = if track.is_main() {
        let position = track
            .items
            .iter()
            .position(|other| Arc::ptr_eq(other, item));
        format!("at position {}", position.unwrap_or_default() + 1)
    } else {
        format!("at {}", seconds(item.start.unwrap_or(0.0), fps))
    };
    let Value::Object(fields) = item.to_value() else {
        return String::new();
    };
    let insert = InsertItem::new(track.id.clone(), fields.clone());
    let added = describe_op(&insert.into(), after, None);
    let label = item_label(after, &item.id);
    let kind = fields["type"].as_str().unwrap_or_default();
    let named = label.strip_suffix(&format!(" ({})", item.id));
    let named = named
        .filter(|_| item.item_type != ItemType::Text)
        .unwrap_or_default();
    let name = named.strip_prefix(&format!("{kind} ")).unwrap_or(named);
    let is_news = !name.is_empty() && !added.contains(name);
    let name = if is_news {
        format!(" ({name})")
    } else {
        String::new()
    };
    let length = seconds(item.duration, fps);
    let is_solid = item.component.as_deref() == Some(SOLID);
    let is_own = |key: &str| !SAID_WHEN_ADDED.contains(&key) && !(is_solid && key == "props");
    let own = fields.iter().filter(|(key, _)| is_own(key));
    let own = own
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let head = format!("{added}{name} {at}, {length} long");
    let lines = std::iter::once(head).chain(field_lines(after, item, &own));
    lines.collect::<Vec<_>>().join(SUB_LINE)
}

/// One line for each field, those of a captions item together.
fn field_lines(after: &Project, item: &Item, set: &Object) -> Vec<String> {
    let is_captions = item.item_type == ItemType::Captions;
    let is_joined = |key: &str| is_captions && OF_CAPTIONS.contains(&key);
    let line = |set: Object| {
        let op = UpdateItem::new(item.id.clone(), set);
        describe_op(&Op::from(op), after, None)
    };
    let joined = set.iter().filter(|(key, _)| is_joined(key));
    let joined: Object = joined
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let joined = Some(joined).filter(|joined| !joined.is_empty()).map(line);
    let single = set.iter().filter(|(key, _)| !is_joined(key));
    let single = single.map(|(key, value)| line(only(key, value)));
    joined.into_iter().chain(single).collect()
}

fn changed_item(after: &Project, was: Placed<'_>, now: Placed<'_>) -> Vec<Change> {
    let fps = after.canvas.fps;
    let mut timing = Vec::new();
    if was.track.id != now.track.id {
        timing.push(format!("moved to track {}", now.track.id));
    }
    let mut changed = |what: &str, from: f64, to: f64| {
        if from != to {
            timing.push(format!("{what} {}", frames_change(from, to, fps)));
        }
    };
    if !now.track.is_main() {
        let start = |item: &Item| item.start.unwrap_or(0.0);
        changed("start", start(was.item), start(now.item));
    }
    changed("length", was.item.duration, now.item.duration);
    let first = |item: &Item| item.in_frame.unwrap_or(0.0);
    changed("source in", first(was.item), first(now.item));
    let id = &now.item.id;
    let timing = (!timing.is_empty())
        .then(|| format!("Changed {}: {}", item_label(after, id), timing.join(", ")));
    let set = changed_fields(&was.item.to_value(), &now.item.to_value(), &UNLISTED);
    let lines = timing.into_iter().chain(field_lines(after, now.item, &set));
    lines
        .map(|text| Change::of_item(text, "Changed", id, None))
        .collect()
}

/// "4.0s → 3.5s". The frames say how much when that rounds to the same text.
fn frames_change(from: f64, to: f64, fps: f64) -> String {
    let (before, after) = (seconds(from, fps), seconds(to, fps));
    let text = format!("{before} → {after}");
    if before != after {
        return text;
    }
    let by = to - from;
    let sign = if by > 0.0 { "+" } else { "−" };
    let plural = if by.abs() == 1.0 { "" } else { "s" };
    let by = uncut_compat::number::to_text(by.abs());
    format!("{text} ({sign}{by} frame{plural})")
}

/// Whether an item plays a media, captions it, or shows it in an element.
fn uses_media(item: &Item, id: &str) -> bool {
    let is_captioned = item.captioned_media().contains(&id);
    is_captioned
        || item.media.as_deref() == Some(id)
        || item
            .props
            .as_ref()
            .is_some_and(|props| refers_to(props, id))
}

fn refers_to(props: &Object, id: &str) -> bool {
    let is_reference = props.len() == 1 && props.get("media").and_then(Value::as_str) == Some(id);
    is_reference || props.values().any(|value| holds_reference(value, id))
}

fn holds_reference(value: &Value, id: &str) -> bool {
    match value {
        Value::Object(object) => refers_to(object, id),
        Value::Array(list) => list.iter().any(|value| holds_reference(value, id)),
        _ => false,
    }
}

/// Media that `edits` put on the timeline and nothing uses any more.
pub fn discarded<'a>(project: &Project, edits: impl Iterator<Item = &'a [Op]>) -> HashSet<Id> {
    let mut inserted = Vec::new();
    edits.for_each(|ops| collect_inserted(ops, &mut inserted));
    let sequences = project.sequences.iter().flatten();
    let tracks = project
        .tracks
        .iter()
        .chain(sequences.flat_map(|sequence| &sequence.tracks));
    let items: Vec<_> = tracks.flat_map(|track| &track.items).collect();
    let is_discarded = |id: &str| {
        inserted.iter().any(|item| uses_media(item, id))
            && !items.iter().any(|item| uses_media(item, id))
    };
    let media = project.media.iter().map(|media| &media.id);
    media.filter(|id| is_discarded(id)).cloned().collect()
}

fn collect_inserted(ops: &[Op], found: &mut Vec<Item>) {
    for op in ops {
        match op {
            Op::InsertItem(op) => found.extend(Item::from_value(op.item.clone().into()).ok()),
            Op::EditSequence(op) => collect_inserted(&op.ops, found),
            _ => {}
        }
    }
}

/// How often each agent's name comes first, to keep the order of a log.
pub fn in_order_of_appearance<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut known = HashMap::new();
    names
        .filter(|name| known.insert(*name, ()).is_none())
        .collect()
}
