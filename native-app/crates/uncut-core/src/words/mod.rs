//! What an edit did, in the words the history and the agents read.

use std::borrow::Cow;

use uncut_compat::number::to_fixed;
use uncut_model::{Frame, Item, ItemType, Project};

use crate::builtin::component_name;
use crate::component::SOLID;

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
            format!("graphic {src}").trim().to_owned().into()
        }
        None => (&item.id).into(),
    }
}
