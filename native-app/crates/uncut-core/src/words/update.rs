//! What `update_item` changed, a clause for each field.

use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json::{is_truthy, join, to_text};
use uncut_compat::number::{round, to_text as number_text};
use uncut_model::{Item, ItemType, Object, Project};

use super::effects::effects_words;
use super::sound::sound_line;
use super::{item_label, quote, seconds_of};
use crate::builtin::component_name;

const QUOTE_LENGTH: usize = 60;
const PROP_LENGTH: usize = 40;
const WORD_LENGTH: usize = 30;

const KEYED: [&str; 8] = [
    "x", "y", "scale", "opacity", "maskX", "maskY", "maskW", "maskH",
];

const CAPTION_FIELDS: [&str; 12] = [
    "edits",
    "breaks",
    "mode",
    "lines",
    "hideFillers",
    "words",
    "start",
    "duration",
    "coversMain",
    "language",
    "translations",
    "shown",
];

pub fn update_line(project: &Project, id: &str, set: &Object) -> String {
    let label = item_label(project, id);
    let fps = project.canvas.fps;
    let mut set = set.clone();
    set.shift_remove("speedSpan");
    set.shift_remove("madeFor");
    let set = &set;
    let only = only_field(set);
    if let Some(("text", Value::String(text))) = only {
        return format!("Changed the text of {id} to {}", quote(text, QUOTE_LENGTH));
    }
    if let Some(("link", link)) = only {
        return match link {
            Value::Null => format!("Unlinked {label}"),
            _ => format!("Linked {label}"),
        };
    }
    if let Some(("gap", gap)) = only {
        return match gap.as_f64().filter(|gap| *gap > 0.0) {
            Some(_) => {
                let gap = seconds_of(gap, fps);
                format!("Left a {gap} gap before {label} on the main track")
            }
            None => format!("Closed the gap before {label} on the main track"),
        };
    }
    if let Some(line) = sound_line(&label, set, fps) {
        return line;
    }
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    let item = items.find(|item| item.id == id);
    if item.is_some_and(|item| item.item_type == ItemType::Captions)
        && let Some(line) = captions_line(&label, set, fps)
    {
        return line;
    }
    look_line(&label, item, set, fps)
}

/// The field of a set that has no other.
pub fn only_field(set: &Object) -> Option<(&str, &Value)> {
    let mut fields = set.iter();
    let (key, value) = fields.next()?;
    fields.next().is_none().then_some((key.as_str(), value))
}

fn look_line(label: &str, item: Option<&Arc<Item>>, set: &Object, fps: f64) -> String {
    let keys: Vec<_> = set.keys().map(String::as_str).collect();
    let mut parts = Vec::new();
    let mut rest = Vec::new();
    for (key, value) in set {
        match clause(key, value, item, fps) {
            Some(clause) => parts.push(clause),
            None => rest.push(key.as_str()),
        }
    }
    if parts.is_empty() {
        return format!("Changed {} on {label}", keys.join(", "));
    }
    let mut tail = parts.join("; ");
    if !rest.is_empty() {
        tail += &format!("; changed {}", rest.join(", "));
    }
    match keys[..] {
        ["transform"] if is_truthy(&set["transform"]) => {
            let place = tail.strip_prefix("position ").unwrap_or(&tail);
            format!("Moved {label} on the canvas to {place}")
        }
        ["keys"] => format!("Keyframed {label}: {tail}"),
        ["animation"] => format!("Animated {label}: {tail}"),
        _ => format!("Restyled {label}: {tail}"),
    }
}

fn clause(key: &str, value: &Value, item: Option<&Arc<Item>>, fps: f64) -> Option<String> {
    let switch = |on: &str, off: &str| {
        let is_on = *value == Value::Bool(true);
        Some(if is_on { on } else { off }.to_owned())
    };
    match (key, value) {
        ("text", Value::String(text)) => Some(format!("text {}", quote(text, QUOTE_LENGTH))),
        ("style", Value::Object(style)) => Some(style_words(style)),
        ("transform", Value::Object(transform)) => Some(place_words(transform)),
        ("transform", Value::Null) => Some("position and size reset".to_owned()),
        ("keys", _) => Some(keys_words(value, fps)),
        ("effects", _) => Some(effects_words(value)),
        ("loop", _) => switch("looped", "not looped"),
        ("hold", _) => switch("holding its last frame", "not holding its last frame"),
        ("speedKeys", _) => Some(ramp_words(value)),
        ("reverse", _) => switch("playing backwards", "playing forwards"),
        ("animation", _) => Some(animation_words(value, fps)),
        ("props", Value::Object(props)) => Some(props_words(props, item)),
        _ => None,
    }
}

/// `String(value)`, also of what isn't there.
pub fn text_of(value: Option<&Value>) -> String {
    value.map_or_else(|| "undefined".to_owned(), to_text)
}

pub fn rounded(value: Option<&Value>) -> String {
    match value.and_then(Value::as_f64) {
        Some(number) => number_text(round(number)),
        None => text_of(value),
    }
}

fn style_words(style: &Object) -> String {
    let words: Vec<_> = style
        .iter()
        .filter_map(|(key, value)| style_word(key, value))
        .collect();
    if words.is_empty() {
        "style reset".to_owned()
    } else {
        words.join(", ")
    }
}

fn style_word(key: &str, value: &Value) -> Option<String> {
    let is_on = is_truthy(value);
    let is_removed = *value == Value::Bool(false);
    let text = to_text(value);
    let fields = value.as_object();
    let field = |key: &str| fields.and_then(|fields| fields.get(key));
    let word = match key {
        "preset" => format!("style {text}"),
        "size" => format!("size {}", rounded(Some(value))),
        "weight" => format!("weight {text}"),
        "color" => format!("colour {text}"),
        "align" => format!("aligned {text}"),
        "font" => format!("font {text}"),
        "tracking" => format!("tracking {text}"),
        "lineHeight" => format!("line height {text}"),
        "uppercase" if is_on => "capitals".to_owned(),
        "uppercase" => "normal case".to_owned(),
        "case" => match text.as_str() {
            "lower" => "lower case".to_owned(),
            "title" => "title case".to_owned(),
            _ => "normal case".to_owned(),
        },
        "italic" if is_on => "italic".to_owned(),
        "italic" => "upright".to_owned(),
        "stroke" if is_removed => "no outline".to_owned(),
        "stroke" if fields.is_some() => {
            let colour = field("color").filter(|colour| is_truthy(colour));
            let colour = colour.map_or_else(String::new, |colour| format!(" {}", to_text(colour)));
            format!("outline {} px{colour}", rounded(field("width")))
        }
        "stroke" => "outline".to_owned(),
        "shadow" if is_removed => "no shadow".to_owned(),
        "shadow" if fields.is_some() => {
            let blur = field("blur").filter(|blur| !blur.is_null());
            format!(
                "shadow blur {}",
                blur.map_or("0".to_owned(), |blur| rounded(Some(blur)))
            )
        }
        "shadow" => "shadow".to_owned(),
        "background" if is_removed => "no box".to_owned(),
        "background" if fields.is_some() => {
            let is_per_line = field("wrap").is_some_and(|wrap| wrap == "lines");
            let shape = if is_per_line {
                "a box per line"
            } else {
                "a box"
            };
            let colour = field("color").filter(|colour| !colour.is_null());
            match colour.map(to_text) {
                Some(colour) => format!("{shape} {colour}").trim().to_owned(),
                None => shape.to_owned(),
            }
        }
        "background" => "box".to_owned(),
        _ => return None,
    };
    Some(word)
}

fn place_words(transform: &Object) -> String {
    let field = |key: &str| transform.get(key);
    let number = |key: &str| field(key).and_then(Value::as_f64);
    let axes = ["x", "y"].into_iter().filter(|axis| field(axis).is_some());
    let place: Vec<_> = axes
        .map(|axis| format!("{axis} {}", rounded(field(axis))))
        .collect();
    let place = if place.is_empty() {
        "default".to_owned()
    } else {
        place.join(", ")
    };
    let size = match (field("w"), field("h")) {
        (Some(w), Some(h)) => format!("box {}×{}", rounded(Some(w)), rounded(Some(h))),
        (Some(w), None) => format!("box {} wide", rounded(Some(w))),
        (None, Some(h)) => format!("box {} high", rounded(Some(h))),
        (None, None) => String::new(),
    };
    let percent = |name: &str| {
        number(name).map(|share| format!("{name} {}%", number_text(round(share * 100.0))))
    };
    let fit = field("fit").and_then(Value::as_str);
    let radius = field("radius").filter(|_| number("radius").is_some_and(|radius| radius > 0.0));
    let more = [
        Some(size).filter(|size| !size.is_empty()),
        fit.map(|fit| format!("fit {fit}")),
        percent("scale"),
        percent("opacity"),
        radius.map(|radius| format!("corners {}", rounded(Some(radius)))),
    ];
    let all: Vec<_> = [format!("position {place}")]
        .into_iter()
        .chain(more.into_iter().flatten())
        .collect();
    all.join(", ")
}

fn keys_words(value: &Value, fps: f64) -> String {
    let keys = value.as_array().map_or(&[][..], Vec::as_slice);
    let lists = KEYED.iter().filter_map(|property| {
        let keyed = keys.iter().filter(|key| key[*property].is_number());
        let times: Vec<_> = keyed.map(|key| seconds_of(&key["frame"], fps)).collect();
        (!times.is_empty()).then(|| format!("{property} at {}", times.join(", ")))
    });
    let lists: Vec<_> = lists.collect();
    if lists.is_empty() {
        "no keys".to_owned()
    } else {
        format!("keys {}", lists.join("; "))
    }
}

fn ramp_words(value: &Value) -> String {
    match value.as_array().map_or(0, Vec::len) {
        0 => "no speed ramp".to_owned(),
        1 => "a speed ramp of 1 key".to_owned(),
        count => format!("a speed ramp of {count} keys"),
    }
}

fn animation_words(value: &Value, fps: f64) -> String {
    let slot = |slot: &str| {
        let module = value[slot]["module"].as_str();
        let module = module.filter(|module| !module.is_empty());
        module.map(|module| (move_name(module), seconds_of(&value[slot]["duration"], fps)))
    };
    let one = |name: &str| match slot(name) {
        Some((module, seconds)) => format!("{module} {name} {seconds}"),
        None => format!("no {name} animation"),
    };
    let repeated = slot("loop").map_or_else(String::new, |(module, seconds)| {
        format!(", {module} loop every {seconds}")
    });
    format!("{}, {}{repeated}", one("in"), one("out"))
}

fn move_name(module: &str) -> &str {
    match module {
        "move.fade" => "fade",
        "move.rise" => "rise",
        "move.slide-left" => "slide left",
        "move.wipe" => "wipe",
        "move.word-by-word" => "word by word",
        "move.zoom" => "zoom",
        "move.typewriter" => "typewriter",
        "move.bounce" => "bounce",
        "move.blur" => "blur",
        "move.scale" => "scale",
        "move.pop" => "pop",
        "move.pulse" => "pulse",
        "move.wiggle" => "wiggle",
        other => other,
    }
}

fn props_words(props: &Object, item: Option<&Arc<Item>>) -> String {
    let component = item.and_then(|item| item.component.as_deref());
    if component.and_then(component_name).is_some() {
        let words: Vec<_> = props
            .iter()
            .map(|(key, value)| match value {
                Value::String(text) => format!("{key} {}", quote(text, PROP_LENGTH)),
                _ => key.clone(),
            })
            .collect();
        return match words.join(", ") {
            words if words.is_empty() => "no props".to_owned(),
            words => words,
        };
    }
    let colour = props.get("color");
    match (props.get("to"), colour) {
        (Some(to), _) => {
            let (from, to) = (text_of(colour), to_text(to));
            format!("colour {from} to {to} (gradient)")
        }
        (None, Some(colour)) => format!("colour {}", to_text(colour)),
        (None, None) => {
            let keys: Vec<_> = props.keys().map(String::as_str).collect();
            format!("props {}", keys.join(", "))
        }
    }
}

/// The corrected words by their id, so that an agent finds them. None when more than the captions'
/// own fields changed.
fn captions_line(label: &str, set: &Object, fps: f64) -> Option<String> {
    let is_own = |key: &String| CAPTION_FIELDS.contains(&key.as_str());
    if set.is_empty() || !set.keys().all(is_own) {
        return None;
    }
    let parts: Vec<_> = set
        .iter()
        .filter_map(|(key, value)| captions_words(key, value, fps))
        .collect();
    Some(format!(
        "Changed the captions {label}: {}",
        parts.join("; ")
    ))
}

fn captions_words(key: &str, value: &Value, fps: f64) -> Option<String> {
    let list = value.as_array().map_or(&[][..], Vec::as_slice);
    let is_on = *value == Value::Bool(true);
    let words = match key {
        "edits" if list.is_empty() => "no corrections".to_owned(),
        "edits" => {
            let edits: Vec<_> = list.iter().map(correction).collect();
            format!("corrections {}", edits.join(", "))
        }
        "breaks" if list.is_empty() => "no forced cards".to_owned(),
        "breaks" => {
            let words: Vec<_> = list
                .iter()
                .map(|word| format!("w{}", to_text(word)))
                .collect();
            format!("new cards at {}", words.join(", "))
        }
        "mode" if value.is_null() => "mode line".to_owned(),
        "mode" => format!("mode {}", to_text(value)),
        "lines" => match value.as_object() {
            Some(lines) => {
                let lines = lines.iter();
                let lines =
                    lines.map(|(key, value)| Value::from(format!("{key} {}", to_text(value))));
                format!("lines {}", join(lines.collect::<Vec<_>>().iter(), ", "))
            }
            None => "default lines".to_owned(),
        },
        "hideFillers" if is_on => "fillers hidden".to_owned(),
        "hideFillers" => "fillers shown".to_owned(),
        "words" => format!("{} words from the transcript", list.len()),
        "translations" if list.is_empty() => "no translations".to_owned(),
        "translations" => {
            let languages: Vec<_> = list.iter().map(translation).collect();
            format!("translations {}", languages.join(", "))
        }
        "shown" if list.is_empty() => "shown as spoken".to_owned(),
        "shown" => {
            let languages: Vec<_> = list.iter().map(to_text).collect();
            format!("shown in {}", languages.join(" and "))
        }
        "duration" if value.is_number() => format!("covering {}", seconds_of(value, fps)),
        _ => return None,
    };
    Some(words)
}

fn translation(translation: &Value) -> String {
    let cards = translation["cards"].as_array().map_or(0, Vec::len);
    format!("{} ({cards} cards)", text_of(translation.get("language")))
}

fn correction(edit: &Value) -> String {
    let word = text_of(edit.get("word"));
    match edit["text"].as_str() {
        None | Some("") => format!("w{word} hidden"),
        Some(text) => format!("w{word} {}", quote(text, WORD_LENGTH)),
    }
}
