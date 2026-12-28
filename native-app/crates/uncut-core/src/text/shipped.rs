//! The fonts that ship with the app, which are the same on every machine.

use serde_json::Value;
use uncut_model::{InsertItem, Item, ItemType, Object, Op, Project};

use super::look::house_font;
use super::placement::look_of;

pub const SHIPPED_SANS: &str = "Inter";
pub const SHIPPED_MONO: &str = "JetBrains Mono";
/// The `textLooks` of a new project: its own "sans" and "mono" are the shipped fonts. In a project
/// with less they are the system's.
pub const TEXT_LOOKS: u32 = 2;

pub fn has_shipped_fonts(project: &Project) -> bool {
    let looks = project.text_looks;
    looks.is_some_and(|looks| looks >= f64::from(TEXT_LOOKS))
}

/// What a text or captions of this style ask for: a family, or a name that the theme gives one.
pub fn font_of(project: &Project, style: Option<&Object>) -> String {
    let own = style.and_then(|style| style.get("font")?.as_str());
    let own = own.filter(|font| !font.is_empty());
    let look = look_of(style);
    let asked = own.unwrap_or_else(|| house_font(&look.font, project.theme.as_ref()));
    asked.to_owned()
}

/// The shipped font that is closest to the system's, for a style that is set in the system's.
pub fn instead_of_system(project: &Project, style: Option<&Object>) -> Option<&'static str> {
    if has_shipped_fonts(project) {
        return None;
    }
    let asked = font_of(project, style);
    let theme = project.theme.as_ref();
    let themed = theme.and_then(|theme| theme.fonts.as_ref()?.get(&asked));
    match asked.as_str() {
        _ if themed.is_some_and(|family| !family.is_empty()) => None,
        "sans" => Some(SHIPPED_SANS),
        "mono" => Some(SHIPPED_MONO),
        _ => None,
    }
}

/// Names a shipped font in the style of a new text or of new captions.
pub fn name_shipped_font(project: &Project, kind: ItemType, style: &mut Option<Object>) {
    if !matches!(kind, ItemType::Text | ItemType::Captions) {
        return;
    }
    if let Some(font) = instead_of_system(project, style.as_ref()) {
        let style = style.get_or_insert_default();
        style.insert("font".to_owned(), font.into());
    }
}

/// The same for the texts and the captions that a plan puts in.
pub fn name_shipped_fonts(project: &Project, ops: &mut [Op]) {
    for op in ops {
        if let Op::InsertItem(InsertItem { item, .. }) = op {
            name_shipped_font_in(project, item);
        }
    }
}

/// The same for an item as it is sent.
pub fn name_shipped_font_in(project: &Project, item: &mut Object) {
    let kind = match item.get("type").and_then(|kind| kind.as_str()) {
        Some("text") => ItemType::Text,
        Some("captions") => ItemType::Captions,
        _ => return,
    };
    let mut style = item
        .get("style")
        .and_then(|style| style.as_object())
        .cloned();
    name_shipped_font(project, kind, &mut style);
    if let Some(style) = style {
        item.insert("style".to_owned(), style.into());
    }
}

/// Names a shipped font in the style that an edit gives a text or captions with a look.
pub fn name_font_of_look(project: &Project, item: &Item, set: &mut Object) {
    let Some(Value::Object(style)) = set.get("style") else {
        return;
    };
    let mut style = Some(style.clone());
    name_shipped_font(project, item.item_type, &mut style);
    set.insert("style".to_owned(), style.into());
}

/// Whether an edit gives an item another of the looks for texts or for captions.
pub fn has_another_look(item: &Item, set: &Object) -> bool {
    let look = |style: Option<&Object>| {
        ["preset", "captionStyle"].map(|key| style.and_then(|style| style.get(key)).cloned())
    };
    let style = set.get("style").and_then(Value::as_object);
    style.is_some() && look(style) != look(item.style.as_ref())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField as _;

    use super::*;

    fn project(looks: Option<u32>, fonts: &Value) -> Project {
        let mut project = json!({
            "format": "uncut/0", "name": "P", "media": [], "tracks": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "theme": { "fonts": fonts },
        });
        if let Some(looks) = looks {
            project["textLooks"] = looks.into();
        }
        Project::from_value(project).unwrap()
    }

    fn named(project: &Project, item: Value) -> Value {
        let mut item = item.as_object().cloned().unwrap();
        name_shipped_font_in(project, &mut item);
        item["style"]["font"].clone()
    }

    #[test]
    fn a_new_text_in_an_older_project_names_a_shipped_font() {
        let title = json!({ "type": "text", "style": { "preset": "text.title" } });
        let label = json!({ "type": "text", "style": { "preset": "text.mono-label" } });
        let kicker = json!({ "type": "text", "style": { "preset": "text.kicker" } });
        let captions = json!({ "type": "captions", "style": { "font": "sans" } });
        let older = project(Some(1), &json!({}));
        assert_eq!(named(&older, title.clone()), SHIPPED_SANS);
        assert_eq!(named(&older, label), SHIPPED_MONO);
        assert_eq!(named(&older, captions), SHIPPED_SANS);
        assert_eq!(named(&older, kicker), Value::Null);
        for kept in [
            project(Some(TEXT_LOOKS), &json!({})),
            project(None, &json!({ "sans": "Avenir" })),
        ] {
            assert_eq!(named(&kept, title.clone()), Value::Null);
        }
    }

    #[test]
    fn another_look_in_an_older_project_names_one_too() {
        let item = json!({ "id": "t", "type": "text", "start": 0, "duration": 30, "text": "Hi",
            "style": { "preset": "text.kicker", "size": 40 } });
        let item = Item::from_value(item).unwrap();
        let older = project(Some(1), &json!({}));
        for (style, is_another, font) in [
            (json!({ "preset": "text.title" }), true, json!(SHIPPED_SANS)),
            (
                json!({ "preset": "text.mono-label" }),
                true,
                json!(SHIPPED_MONO),
            ),
            (json!({ "preset": "text.big-title" }), true, Value::Null),
            (
                json!({ "preset": "text.kicker", "size": 50 }),
                false,
                Value::Null,
            ),
        ] {
            let mut set = json!({ "style": style }).as_object().cloned().unwrap();
            assert_eq!(has_another_look(&item, &set), is_another);
            name_font_of_look(&older, &item, &mut set);
            assert_eq!(set["style"]["font"], font);
        }
    }
}
