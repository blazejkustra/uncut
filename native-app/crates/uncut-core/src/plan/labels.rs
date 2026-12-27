use serde_json::Value;
use uncut_compat::json::to_text;
use uncut_compat::text::trim;
use uncut_model::{Item, ItemType, Object, Project};

use crate::builtin::DRAWN_COMPONENTS;
use crate::component::SOLID;

const MARKS: [&str; 4] = ["[[", "]]", "**", "`"];

/// What the timeline calls an item: its text, a background's colours, a component with its words,
/// its own name, or its media's.
pub fn item_name(project: &Project, item: &Item) -> String {
    let has_name = item.name.as_ref().is_some_and(|name| !name.is_empty());
    let media = |id: &Option<String>| {
        let media = id.as_ref().filter(|id| !id.is_empty());
        media.and_then(|id| project.media.iter().find(|media| media.id == *id))
    };
    let own = match item.item_type {
        ItemType::Text => item.text.as_deref().map(plain),
        _ if has_name => None,
        ItemType::Component if item.component.as_deref() == Some(SOLID) => {
            Some(background_name(item.props.as_ref()))
        }
        ItemType::Component => component_label(item),
        ItemType::Graphic => {
            let src = item.src.as_deref().filter(|src| !src.is_empty());
            src.map(|src| {
                let file = src.strip_prefix("graphics/").unwrap_or(src);
                format!("Graphic: {file}")
            })
        }
        ItemType::Captions => {
            let source = project.media.iter();
            let mut source = source.filter(|media| Some(&media.id) == item.source.as_ref());
            let source = source.next();
            let others = match item.captioned_media().len() {
                0 | 1 => String::new(),
                count => format!(" and {} more", count - 1),
            };
            let name = source.map(|source| format!("Captions of {}{others}", source.name));
            Some(name.unwrap_or_else(|| "Captions".to_owned()))
        }
        _ => None,
    };
    let media = || media(&item.media).map(|media| media.name.clone());
    own.or_else(|| item.name.clone())
        .or_else(media)
        .unwrap_or_else(|| item.id.clone())
}

/// A text without its markup, on one line.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        if let Some(mark) = MARKS.iter().find(|mark| rest.starts_with(**mark)) {
            rest = &rest[mark.len()..];
            continue;
        }
        plain.push(if character == '\n' { ' ' } else { character });
        rest = &rest[character.len_utf8()..];
    }
    plain
}

/// "Background #0B1D3A", "Gradient #0B1D3A → #3B1E54"
fn background_name(props: Option<&Object>) -> String {
    let prop = |key: &str| props.and_then(|props| props.get(key));
    let colour = |value: Option<&Value>| {
        let colour = value.and_then(Value::as_str);
        colour.unwrap_or("default").to_owned()
    };
    let from = colour(prop("color"));
    let Some(to) = prop("to") else {
        return format!("Background {from}");
    };
    let is_radial = prop("gradient").and_then(Value::as_str) == Some("radial");
    let kind = if is_radial {
        "Radial gradient"
    } else {
        "Gradient"
    };
    format!("{kind} {from} → {}", colour(Some(to)))
}

/// "Code block: npm install". None for a component Uncut has no drawing for.
fn component_label(item: &Item) -> Option<String> {
    let id = item.component.as_deref()?;
    let manifest = DRAWN_COMPONENTS
        .iter()
        .find(|manifest| manifest["id"] == id)?;
    let name = to_text(&manifest["name"]);
    let prop = |key: &str| item.props.as_ref()?.get(key);
    let first_line = prop("lines").and_then(|lines| lines.get(0)?.get("text"));
    let words = [prop("title"), prop("code"), first_line, prop("device")];
    let words = words.into_iter().flatten().filter_map(Value::as_str);
    let words = { words }.find(|words| !trim(words).is_empty());
    Some(match words {
        Some(words) => format!("{name}: {words}"),
        None => name,
    })
}
