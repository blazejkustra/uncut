//! What an edit did, in the words the history and the agents read.

mod ahead;
mod effects;
mod sound;
mod update;

use std::borrow::Cow;

use serde_json::Value;
use uncut_compat::json::{is_truthy, join, to_text};
use uncut_compat::number::{self, to_fixed};
use uncut_compat::text::{trim, utf16_len};
use uncut_model::{Frame, InsertItem, Item, ItemType, MoveItem, Object, Op, Project};

use crate::builtin::component_name;
use crate::component::SOLID;
pub use ahead::announce_op;
use sound::{check_line, in_the_past, master_line, track_line};
use update::{only_field, text_of, update_line};

/// "1.5s", without a sign.
pub fn seconds(frames: Frame, fps: f64) -> String {
    format!("{}s", to_fixed(frames.abs() / fps, 1))
}

/// An item by its name and id, or by the bare id when the timeline doesn't have it.
pub fn item_label(project: &Project, id: &str) -> String {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    match items.find(|item| item.id == id) {
        Some(item) => format!("{} ({id})", name_of(project, item)),
        None => id.to_owned(),
    }
}

fn name_of<'a>(project: &'a Project, item: &'a Item) -> Cow<'a, str> {
    if let Some(name) = &item.name {
        return name.into();
    }
    if let Some(text) = item.text.as_ref().filter(|text| !text.is_empty()) {
        return format!("text \"{}\"", text.replace('\n', " ")).into();
    }
    let media = item.media.as_ref().filter(|id| !id.is_empty());
    let media = media.and_then(|id| project.media.iter().find(|media| media.id == *id));
    if let Some(media) = media {
        return (&media.name).into();
    }
    match item.component.as_deref() {
        Some(SOLID) => "background".into(),
        Some(component) => component_name(component).map_or(component.into(), Cow::from),
        None if item.item_type == ItemType::Graphic => {
            let src = item.src.as_deref().unwrap_or_default();
            trim(&format!("graphic {src}")).to_owned().into()
        }
        None => (&item.id).into(),
    }
}

/// The seconds of a JSON number of frames. What isn't there counts as none.
fn seconds_of(frames: &Value, fps: f64) -> String {
    seconds(frames.as_f64().unwrap_or(0.0), fps)
}

/// A text on one line, cut short. The limit counts UTF-16 units.
fn quote(text: &str, limit: usize) -> String {
    let flat = text.replace('\n', " / ");
    if utf16_len(&flat) <= limit {
        return format!("\"{flat}\"");
    }
    let mut length = 0;
    let fits = |character: &char| {
        length += character.len_utf16();
        length < limit
    };
    let short: String = flat.chars().take_while(fits).collect();
    format!("\"{short}…\"")
}

/// An op as the history and an agent's note tell it. `project` is the one the edit led to, and
/// `summary` what its author called the edit.
pub fn describe_op(op: &Op, project: &Project, summary: Option<&str>) -> String {
    let hint = summary.filter(|hint| !hint.is_empty());
    let label = |id: &str| item_label(project, id);
    let seconds = |frames| seconds(frames, project.canvas.fps);
    let way = |frames: Frame| if frames > 0.0 { "later" } else { "earlier" };
    match op {
        Op::TrimItem(op) => {
            let done = if op.frames > 0.0 {
                "Trimmed"
            } else {
                "Extended"
            };
            let (item, by) = (label(&op.item), seconds(op.frames));
            format!("{done} {item} by {by} at the {}", op.edge)
        }
        Op::NestItems(op) => {
            let what = match &op.items[..] {
                [item] => label(item),
                items => format!("{} items", items.len()),
            };
            let name = op.name.as_ref().unwrap_or(&op.sequence);
            format!("Nested {what} into sequence {name}")
        }
        Op::UnnestItem(op) => format!("Put {} back on Main", label(&op.item)),
        Op::EditSequence(op) => {
            let inner = op.ops.iter().map(|op| describe_op(op, project, hint));
            let inner = inner.collect::<Vec<_>>().join("; ");
            format!("In sequence {}: {inner}", op.sequence)
        }
        Op::DeleteSequence(op) => format!("Deleted sequence {}", op.sequence),
        Op::SlipItem(op) => format!(
            "Slipped {} {} {} in its media",
            label(&op.item),
            seconds(op.frames),
            way(op.frames)
        ),
        Op::RollEdit(op) => format!(
            "Rolled the cut after {} {} {}",
            label(&op.item),
            seconds(op.frames),
            way(op.frames)
        ),
        Op::UpdateItem(op) => update_line(project, &op.item, &op.set),
        Op::SplitItem(op) => format!("Split {} at {}", label(&op.item), seconds(op.at)),
        Op::MoveItem(op) => move_line(project, op),
        Op::DeleteItem(op) => format!("Deleted {}", op.item),
        Op::InsertItem(op) => insert_line(op),
        Op::SetTransition(op) if is_truthy(&op.transition) => {
            let module = text_of(op.transition.get("module"));
            format!("Set {module} into {}", label(&op.item))
        }
        Op::SetTransition(op) => format!("Removed the transition into {}", label(&op.item)),
        Op::UpdateTrack(op) => track_line(&op.track, &op.set, hint)
            .unwrap_or_else(|| format!("Changed {} on track {}", keys_of(&op.set), op.track)),
        Op::AddTrack(op) => {
            let id = text_of(op.track.get("id"));
            let kind = op.track.get("kind").filter(|kind| !kind.is_null());
            let kind = kind.map_or_else(String::new, to_text);
            let name = op.track.get("name").filter(|name| is_truthy(name));
            let track = match name {
                Some(name) => format!("\"{}\" ({id})", to_text(name)),
                None => id,
            };
            format!("Added {kind} track {track}").replacen("  ", " ", 1)
        }
        Op::DeleteTrack(op) => format!("Deleted track {}", op.track),
        Op::AddMedia(op) => {
            let field = |key: &str| text_of(op.media.get(key));
            format!("Added media {} ({})", field("name"), field("id"))
        }
        Op::UpdateMedia(op) => {
            let media = media_label(project, &op.media);
            if op.set.contains_key("path") {
                format!("Swapped in a new file for {media}")
            } else {
                format!("Changed {} of media {media}", keys_of(&op.set))
            }
        }
        Op::DeleteMedia(op) => {
            format!(
                "Removed media {} from the project",
                media_label(project, &op.media)
            )
        }
        Op::UpdateProject(op) => project_line(&op.set, hint),
        Op::ResolveReviewNotes(op) => {
            let done = match op.resolved {
                Some(false) => "Reopened",
                _ => "Resolved",
            };
            let count = op.notes.len();
            let plural = if count == 1 { "" } else { "s" };
            format!("{done} {count} review note{plural}")
        }
    }
}

fn keys_of(set: &Object) -> String {
    let keys: Vec<_> = set.keys().map(String::as_str).collect();
    keys.join(", ")
}

fn media_label(project: &Project, id: &str) -> String {
    let media = project.media.iter().find(|media| media.id == id);
    let name = media.map_or(id, |media| &media.name);
    format!("{name} ({id})")
}

fn move_line(project: &Project, op: &MoveItem) -> String {
    let mut line = format!("Moved {}", item_label(project, &op.item));
    if let Some(track) = op.track.as_ref().filter(|track| !track.is_empty()) {
        line += &format!(" to track {track}");
    }
    if let Some(start) = op.start {
        line += &format!(" to {}", seconds(start, project.canvas.fps));
    }
    if let Some(index) = op.index {
        line += &format!(" to position {}", number::to_text(index + 1.0));
    }
    line
}

fn insert_line(op: &InsertItem) -> String {
    let given = |key: &str| op.item.get(key).filter(|value| !value.is_null());
    let id = text_of(op.item.get("id"));
    let kind = text_of(op.item.get("type"));
    let component = given("component").and_then(Value::as_str);
    let what = match kind.as_str() {
        "component" if component == Some(SOLID) => {
            let prop = |key: &str| given("props").and_then(|props| props.get(key));
            let colour = match prop("to") {
                Some(to) => format!("gradient {} to {}", text_of(prop("color")), to_text(to)),
                None => {
                    let colour = prop("color").filter(|colour| !colour.is_null());
                    colour.map_or_else(|| "default colour".to_owned(), to_text)
                }
            };
            format!("background {id} ({colour})")
        }
        "component" => {
            let name = component.and_then(component_name);
            format!("{} {id}", name.unwrap_or(kind))
        }
        "graphic" => {
            let src = given("src").map_or_else(|| "no file".to_owned(), to_text);
            format!("graphic {id} ({src})")
        }
        "captions" => {
            let source = text_of(op.item.get("source"));
            let mode = given("mode").map_or_else(|| "line".to_owned(), to_text);
            let words = given("words").and_then(Value::as_array).map_or(0, Vec::len);
            format!("captions {id} of {source} ({mode} mode, {words} words)")
        }
        _ => format!("{kind} {id}"),
    };
    format!("Added {what} on track {}", op.track)
}

fn project_line(set: &Object, hint: Option<&str>) -> String {
    let line = match only_field(set) {
        Some(("master", master)) => master_line(master, hint),
        Some(("sections", sections)) => {
            let line = hint.map(in_the_past);
            Some(line.unwrap_or_else(|| sections_line(sections)))
        }
        Some(("checks", checks)) => {
            let line = check_line(hint);
            Some(line.unwrap_or_else(|| checks_line(checks)))
        }
        Some(("motionBlur", blur)) => Some(motion_blur_line(blur)),
        Some(("reviewNotes", _)) => Some("Changed the review notes".to_owned()),
        _ => None,
    };
    line.unwrap_or_else(|| format!("Changed project {}", keys_of(set)))
}

fn sections_line(sections: &Value) -> String {
    let sections = sections.as_array().into_iter().flatten();
    let marked: Vec<_> = sections
        .map(|section| {
            let is_locked = section["state"] == "locked";
            let state = if is_locked { "locked" } else { "to redo" };
            let frame = |key: &str| text_of(section.get(key));
            format!("{state} {}–{}", frame("start"), frame("end"))
        })
        .collect();
    if marked.is_empty() {
        "Cleared the marked sections".to_owned()
    } else {
        format!("Marked sections: {}", marked.join(", "))
    }
}

fn checks_line(checks: &Value) -> String {
    match checks["disabled"].as_array() {
        Some(off) if !off.is_empty() => {
            format!("Set the checks turned off to {}", join(off.iter(), ", "))
        }
        _ => "Turned every check back on".to_owned(),
    }
}

fn motion_blur_line(blur: &Value) -> String {
    if !is_truthy(blur) {
        return "Set motion blur back to its defaults".to_owned();
    }
    let number = |key: &str| blur[key].as_f64().map(number::to_text);
    let is_on = blur["on"].as_bool();
    let parts = [
        is_on.map(|is_on| if is_on { "on" } else { "off" }.to_owned()),
        number("samples").map(|samples| format!("{samples} samples")),
        number("shutter").map(|shutter| format!("{shutter}° shutter")),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    if parts.is_empty() {
        "Changed motion blur".to_owned()
    } else {
        format!("Set motion blur: {}", parts.join(", "))
    }
}
