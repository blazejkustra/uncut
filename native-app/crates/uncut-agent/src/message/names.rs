//! Names instead of ids, for people.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use regex::Captures;
use serde_json::Value;
use uncut_compat::json;
use uncut_compat::text::{trim, utf16_len};
use uncut_model::{Item, ItemType, Media, Project};

use crate::js::{head, patterns};

patterns! {
    MARKS = r"\[\[|\]\]|\*\*|`";
    SPACES = r"\s+";
    ID_IN_BRACKETS = r" \(([A-Za-z0-9_.:-]+)\)";
    WORD = r"[\w-]+";
    MEDIA_ID = r"^m-[a-z0-9][a-z0-9-]*$";
    READS_AS_ID = r"[-\d]";
}

/// The names of the built-in components, effects and transitions by their ids.
static CATALOGUE: LazyLock<Value> = LazyLock::new(|| {
    json::parse(include_str!("../../assets/names.json")).expect("the app's own list is JSON")
});

pub fn component_name(id: &str) -> Option<&'static str> {
    CATALOGUE["components"][id].as_str()
}

pub fn effect_name(id: &str) -> Option<&'static str> {
    CATALOGUE["effects"][id].as_str()
}

/// Its id without the prefix when nobody named it.
pub fn transition_name(id: &str) -> &str {
    let known = CATALOGUE["transitions"][id].as_str();
    known.unwrap_or_else(|| id.strip_prefix("transition.").unwrap_or(id))
}

pub fn one_line(text: &str) -> String {
    let text = MARKS.replace_all(text, "");
    trim(&SPACES.replace_all(&text, " ")).to_string()
}

/// The text, or its beginning and "…".
pub fn clip(text: &str, length: usize) -> String {
    if utf16_len(text) <= length {
        return text.to_string();
    }
    let start = head(text, length - 1);
    start
        .trim_end_matches(uncut_compat::text::is_white_space)
        .to_string()
        + "…"
}

pub fn media_of<'a>(project: &'a Project, id: Option<&str>) -> Option<&'a Arc<Media>> {
    let id = id.filter(|id| !id.is_empty())?;
    project.media.iter().find(|media| media.id == id)
}

/// Its name, its text, the name of its media, or what it is.
pub fn item_name(project: &Project, item: &Item) -> String {
    if let Some(name) = item.name.as_ref().filter(|name| !name.is_empty()) {
        return name.clone();
    }
    if let Some(text) = item.text.as_ref().filter(|text| !trim(text).is_empty()) {
        return clip(&one_line(text), 40);
    }
    if item.item_type == ItemType::Captions {
        return match media_of(project, item.source.as_deref()) {
            Some(source) => match item.captioned_media().len() {
                0 | 1 => format!("Captions of {}", source.name),
                count => format!("Captions of {} and {} more", source.name, count - 1),
            },
            None => "Captions".to_string(),
        };
    }
    if let Some(media) = media_of(project, item.media.as_deref()) {
        return media.name.clone();
    }
    match item.item_type {
        ItemType::Component if item.component.as_deref() == Some("component.solid") => {
            "Background".to_string()
        }
        ItemType::Component => component_words(item).unwrap_or_else(|| "Item".to_string()),
        ItemType::Graphic if item.src.is_some() => {
            let src = item.src.as_deref().unwrap_or_default();
            format!("Graphic {}", src.strip_prefix("graphics/").unwrap_or(src))
        }
        ItemType::Text => "Text".to_string(),
        ItemType::Audio => "Sound".to_string(),
        ItemType::Clip => "Clip".to_string(),
        _ => "Item".to_string(),
    }
}

fn component_words(item: &Item) -> Option<String> {
    let name = component_name(item.component.as_deref()?)?;
    let props = item.props.as_ref();
    let text = |key: &str| {
        props?
            .get(key)?
            .as_str()
            .filter(|text| !trim(text).is_empty())
    };
    Some(match text("title").or_else(|| text("code")) {
        Some(words) => format!("{name}: {}", clip(words, 30)),
        None => name.to_string(),
    })
}

/// The names of everything in a project, by id.
#[derive(Debug)]
pub struct Names {
    project: Arc<Project>,
    names: HashMap<String, String>,
    /// Items whose ids can't be taken for words.
    items: HashMap<String, String>,
}

impl Names {
    pub fn of(project: &Arc<Project>) -> Self {
        let mut names = HashMap::new();
        let mut items = HashMap::new();
        for track in &project.tracks {
            names.insert(track.id.clone(), track.name.clone());
            for item in &track.items {
                let name = item_name(project, item);
                if READS_AS_ID.is_match(&item.id) && !item.id.starts_with("m-") {
                    items.insert(item.id.clone(), name.clone());
                }
                names.insert(item.id.clone(), name);
            }
        }
        let media = project.media.iter();
        names.extend(media.map(|media| (media.id.clone(), media.name.clone())));
        Self {
            project: Arc::clone(project),
            names,
            items,
        }
    }

    pub fn are_of(&self, project: &Arc<Project>) -> bool {
        Arc::ptr_eq(&self.project, project)
    }
}

/// A text for people: ids become names, and an id behind a name goes.
pub fn friendly(names: Option<&Names>, text: &str) -> String {
    let name_of = |id: &str| names.and_then(|names| names.names.get(id));
    let text = ID_IN_BRACKETS.replace_all(text, |found: &Captures<'_>| {
        let is_id = name_of(&found[1]).is_some() || found[1].starts_with("m-");
        if is_id {
            String::new()
        } else {
            found[0].to_string()
        }
    });
    let text = WORD.replace_all(&text, |found: &Captures<'_>| {
        let word = &found[0];
        if !MEDIA_ID.is_match(word) {
            return word.to_string();
        }
        name_of(word)
            .cloned()
            .unwrap_or_else(|| word[2..].to_string())
    });
    let Some(names) = names.filter(|names| !names.items.is_empty()) else {
        return text.into_owned();
    };
    let named = WORD.replace_all(&text, |found: &Captures<'_>| {
        names
            .items
            .get(&found[0])
            .cloned()
            .unwrap_or_else(|| found[0].to_string())
    });
    named.into_owned()
}
