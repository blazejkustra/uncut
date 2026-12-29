//! Who made the sounds that came from a library.

use std::collections::HashSet;

use serde_json::{Value, json};
use uncut_compat::json::to_text;

const OPENVERSE: &str = "library.openverse";

/// None when nothing came from a library.
pub fn summary(project: &Value) -> Option<Value> {
    let mut seen = HashSet::new();
    let media = project["media"].as_array().into_iter().flatten();
    let credits = media
        .filter_map(credit)
        .filter(|credit| seen.insert(to_text(&credit["libraryId"])));
    let (named, free): (Vec<_>, Vec<_>) = credits.partition(|credit| credit["license"] == "by");
    if named.is_empty() && free.is_empty() {
        return None;
    }
    Some(json!({
        "needAttribution": named.iter().map(|credit| short(credit)).collect::<Vec<_>>(),
        "publicDomain": free.iter().map(|credit| short(credit)).collect::<Vec<_>>(),
        "text": to_paste(&named, &free),
    }))
}

fn credit(media: &Value) -> Option<&Value> {
    let source = &media["source"];
    let is_library = source["module"].as_str()?.starts_with("library.");
    let is_whole =
        source["title"].is_string() && matches!(source["license"].as_str()?, "cc0" | "by");
    (is_library && is_whole).then_some(source)
}

fn short(credit: &Value) -> Value {
    let license = match credit["license"] == "by" {
        true => format!("CC BY {}", text(credit, "licenseVersion")),
        false => "CC0".to_string(),
    };
    let mut short = json!({ "title": credit["title"] });
    for (key, from) in [
        ("creator", "creator"),
        ("license", ""),
        ("url", "landingUrl"),
    ] {
        let value = if key == "license" {
            Some(json!(license))
        } else {
            credit.get(from).cloned()
        };
        if let Some(value) = value {
            short[key] = value;
        }
    }
    short
}

fn text(credit: &Value, key: &str) -> String {
    credit.get(key).map_or("undefined".to_string(), to_text)
}

/// For the description of the video.
fn to_paste(named: &[&Value], free: &[&Value]) -> String {
    let mut lines = Vec::new();
    let by = |credit: &Value| {
        let [title, creator, place] =
            ["title", "creator", "landingUrl"].map(|key| text(credit, key));
        format!("\"{title}\" by {creator} ({place})")
    };
    if !named.is_empty() {
        lines.push("Music and sound".to_string());
        lines.extend(named.iter().map(|credit| {
            let [version, address] = ["licenseVersion", "licenseUrl"].map(|key| text(credit, key));
            format!("{}, licensed under CC BY {version} ({address})", by(credit))
        }));
    }
    if !free.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push("Public domain (CC0)".to_string());
        lines.extend(free.iter().map(|credit| by(credit)));
    }
    if named
        .iter()
        .chain(free)
        .any(|credit| credit["module"] == OPENVERSE)
    {
        lines.extend([
            String::new(),
            "Found with Openverse (openverse.org)".to_string(),
        ]);
    }
    lines.join("\n") + "\n"
}
