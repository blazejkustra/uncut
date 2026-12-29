//! How a text looks and moves.

use serde_json::{Value as Json, json};
use uncut_core::plan::whole_words;
use uncut_core::text::{Align, look_of_preset, name_font_of_look};
use uncut_model::{JsonField as _, Object, Op, TimedModule};

use super::super::board::Board;
use super::boxes::set_box;
use super::item::{one, set_item};
use super::{Plan, Planned, placed};
use crate::outlines::with_outlines;
use crate::values::{Slot, TextNow, Value, animation, text_look};

/// A null takes a field away, and the look's shows again.
pub fn set_style(board: &Board, id: &str, change: Object, summary: &str) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut style = clip.item.style.clone().unwrap_or_default();
    for (key, value) in change {
        match value.is_null() {
            true => drop(style.shift_remove(&key)),
            false => drop(style.insert(key, value)),
        }
    }
    let style = match style.is_empty() {
        true => Json::Null,
        false => Json::Object(style),
    };
    set_item(board, id, one("style", style), summary)
}

/// In letters small enough that its words stay whole.
pub fn set_text(board: &Board, id: &str, text: &str) -> Planned {
    let clip = board.at(placed(board, id)?);
    let plan = set_item(
        board,
        id,
        one("text", text),
        format!("Text of {}", clip.name),
    )?;
    Ok(with_whole_words(board, plan))
}

/// The same while it is typed: at rest, and there even without a letter.
pub fn show_text(board: &Board, id: &str, text: &str) -> Planned {
    let text = if text.is_empty() { " " } else { text };
    let mut set = one("text", text);
    set.insert("animation".to_string(), Json::Null);
    Ok(with_whole_words(board, set_item(board, id, set, "")?))
}

/// Makes the texts that a plan adds or writes smaller where a word would go on in the next line.
pub fn with_whole_words(board: &Board, mut plan: Plan) -> Plan {
    let written = plan.ops.iter().filter_map(|op| match op {
        Op::InsertItem(op) => op.item.get("id")?.as_str().map(str::to_string),
        Op::UpdateItem(op) => op.set.contains_key("text").then(|| op.item.to_string()),
        _ => None,
    });
    let written: Vec<String> = written.collect();
    let Some(made) = plan.made(board) else {
        return plan;
    };
    let written = written.iter().map(String::as_str);
    let smaller = with_outlines(|ruler| whole_words(&made, written, ruler));
    plan.ops.extend(smaller);
    plan
}

/// What a look decides, taken off so that another one shows.
const OF_THE_LOOK: [&str; 8] = [
    "font",
    "tracking",
    "lineHeight",
    "uppercase",
    "case",
    "stroke",
    "shadow",
    "background",
];

fn without_own() -> Object {
    OF_THE_LOOK
        .map(|key| (key.to_string(), Json::Null))
        .into_iter()
        .collect()
}

/// One of the built-in looks, at its own size on this canvas.
pub fn set_look_of_text(board: &Board, id: &str, preset: &str) -> Planned {
    let look = look_of_preset(Some(preset));
    let mut change = without_own();
    let size = (board.project.canvas.height * look.size).round();
    change.extend(one("preset", preset));
    change.extend(one("size", size.to_value()));
    change.extend(one("weight", look.weight.to_value()));
    let plan = set_style(board, id, change, "Look of the text")?;
    Ok(with_font_of_look(board, id, plan))
}

/// A look brings a font that every machine has.
pub fn with_font_of_look(board: &Board, id: &str, mut plan: Plan) -> Plan {
    let Some(clip) = board.clip(id) else {
        return plan;
    };
    let own = clip.item.style.clone().map(Json::Object);
    plan.ops.retain_mut(|op| {
        let Op::UpdateItem(op) = op else { return true };
        name_font_of_look(&board.project, &clip.item, &mut op.set);
        op.set.len() > 1 || op.set.get("style") != own.as_ref()
    });
    plan
}

pub fn set_align(board: &Board, id: &str, align: Align) -> Planned {
    let name = match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    };
    set_style(board, id, one("align", name), "Align the text")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Letters {
    AsTyped,
    Capitals,
    Lower,
    Title,
}

impl Letters {
    pub const ALL: [Self; 4] = [Self::AsTyped, Self::Capitals, Self::Lower, Self::Title];

    pub fn name(self) -> &'static str {
        match self {
            Self::AsTyped => "As typed",
            Self::Capitals => "Capitals",
            Self::Lower => "Lower case",
            Self::Title => "Title case",
        }
    }

    pub fn of(board: &Board, clip: &super::super::board::Clip) -> Self {
        let style = clip.item.style.as_ref();
        let own = |key: &str| style.and_then(|style| style.get(key));
        match (own("case").and_then(Json::as_str), own("uppercase")) {
            (Some("lower"), _) => Self::Lower,
            (Some("title"), _) => Self::Title,
            (_, Some(Json::Bool(is_upper))) if *is_upper => Self::Capitals,
            (_, Some(_)) => Self::AsTyped,
            _ if text_look(board, &clip.item).look.uppercase => Self::Capitals,
            _ => Self::AsTyped,
        }
    }
}

pub fn set_letters(board: &Board, id: &str, letters: Letters) -> Planned {
    let clip = board.at(placed(board, id)?);
    let look_has_capitals = text_look(board, &clip.item).look.uppercase;
    let (uppercase, case) = match letters {
        Letters::AsTyped if look_has_capitals => (json!(false), Json::Null),
        Letters::AsTyped => (Json::Null, Json::Null),
        Letters::Capitals => (json!(true), Json::Null),
        Letters::Lower => (json!(false), json!("lower")),
        Letters::Title => (json!(false), json!("title")),
    };
    let change = Object::from_iter([
        ("uppercase".to_string(), uppercase),
        ("case".to_string(), case),
    ]);
    set_style(board, id, change, "Letters of the text")
}

/// What lies around the letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Around {
    Stroke,
    Shadow,
    Box,
}

impl Around {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stroke => "Outline",
            Self::Shadow => "Shadow",
            Self::Box => "Background",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Stroke => "stroke",
            Self::Shadow => "shadow",
            Self::Box => "background",
        }
    }

    pub fn is_on(self, now: &TextNow) -> bool {
        match self {
            Self::Stroke => now.decor.stroke.is_some(),
            Self::Shadow => now.decor.shadow.is_some(),
            Self::Box => now.decor.background.is_some(),
        }
    }

    /// As it is drawn now, or as it starts.
    fn now(self, now: &TextNow) -> Object {
        let size = now.place.size;
        let decor = &now.decor;
        let fields = match self {
            Self::Stroke => {
                let own = decor.stroke.as_ref();
                json!({
                    "width": own.map_or((size * 0.04).round().max(2.0), |it| it.width).to_value(),
                    "color": own.and_then(|it| it.color.clone()).unwrap_or("#000000".into()),
                })
            }
            Self::Shadow => {
                let own = decor.shadow.as_ref();
                let number = |read: fn(&uncut_core::text::Shadow) -> Option<f64>, start: f64| {
                    own.and_then(read).unwrap_or(start).to_value()
                };
                json!({
                    "x": number(|it| it.x, 0.0),
                    "y": number(|it| it.y, 4.0),
                    "blur": number(|it| it.blur, 16.0),
                    "color": own.and_then(|it| it.color.clone()).unwrap_or("#000000".into()),
                    "opacity": number(|it| it.opacity, 0.6),
                })
            }
            Self::Box => {
                let own = decor.background.as_ref();
                let number = |read: fn(&uncut_core::text::Background) -> Option<f64>,
                              start: f64| {
                    own.and_then(read).unwrap_or(start).to_value()
                };
                let mut fields = json!({
                    "color": own.map_or("#000000".into(), |it| it.color.clone()),
                    "opacity": number(|it| it.opacity, 0.7),
                    "padding": number(|it| it.padding, (size * 0.35).round()),
                    "radius": number(|it| it.radius, (size * 0.18).round()),
                });
                if own.is_some_and(|it| it.around_lines) {
                    fields["wrap"] = json!("lines");
                }
                fields
            }
        };
        match fields {
            Json::Object(fields) => fields,
            _ => Object::new(),
        }
    }
}

pub fn switch_around(board: &Board, id: &str, around: Around, is_on: bool) -> Planned {
    let clip = board.at(placed(board, id)?);
    let value = match is_on {
        true => Json::Object(around.now(&text_look(board, &clip.item))),
        false => json!(false),
    };
    let verb = if is_on { "Add" } else { "Remove" };
    let summary = format!("{verb} the {}", around.name().to_lowercase());
    set_style(board, id, one(around.key(), value), &summary)
}

pub fn set_around(board: &Board, id: &str, around: Around, key: &str, value: Json) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut fields = around.now(&text_look(board, &clip.item));
    fields.insert(key.to_string(), value);
    let value = Json::Object(fields);
    set_style(board, id, one(around.key(), value), around.name())
}

/// A number of the text's look, in what the interface shows.
pub fn set_text_number(board: &Board, id: &str, value: Value, now: f64, frame: f64) -> Planned {
    let plain = |key: &str, now: f64, summary: &str| {
        set_style(board, id, one(key, now.to_value()), summary)
    };
    let around = |around, key: &str, now: f64| set_around(board, id, around, key, now.to_value());
    match value {
        Value::TextSize => plain("size", now.round().max(1.0), "Text size"),
        Value::LetterSpacing => plain("tracking", now, "Letter spacing"),
        Value::LineHeight => plain("lineHeight", now, "Line height"),
        Value::StrokeWidth => around(Around::Stroke, "width", now),
        Value::ShadowX => around(Around::Shadow, "x", now),
        Value::ShadowY => around(Around::Shadow, "y", now),
        Value::ShadowBlur => around(Around::Shadow, "blur", now),
        Value::ShadowOpacity => around(Around::Shadow, "opacity", now / 100.0),
        Value::BoxPadding => around(Around::Box, "padding", now),
        Value::BoxRadius => around(Around::Box, "radius", now),
        Value::BoxOpacity => around(Around::Box, "opacity", now / 100.0),
        _ => set_box(board, id, value, now, frame),
    }
}

fn usual_length(board: &Board, slot: Slot) -> f64 {
    match slot {
        Slot::Loop => board.fps.round(),
        _ => (board.fps / 3.0).round().max(1.0),
    }
}

/// How a text comes, goes or moves while it stays. None: it doesn't.
pub fn set_animation(
    board: &Board,
    id: &str,
    slot: Slot,
    module: Option<&str>,
    length: Option<f64>,
) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut slots = clip.item.animation.clone().unwrap_or_default();
    let known = animation(&clip.item, slot);
    match module {
        None => drop(slots.shift_remove(slot.key())),
        Some(module) => {
            let length = length
                .or(known.map(|it| it.duration))
                .unwrap_or_else(|| usual_length(board, slot));
            let length = length.round().clamp(1.0, clip.duration);
            let params = known
                .filter(|it| it.module == module)
                .and_then(|it| it.params.clone());
            let mut timed = TimedModule::new(module.to_string(), length);
            timed.params = params;
            slots.insert(slot.key().to_string(), timed);
        }
    }
    let slots = match slots.is_empty() {
        true => Json::Null,
        false => slots.to_value(),
    };
    let summary = format!("Animation of {}", clip.name);
    set_item(board, id, one("animation", slots), summary)
}

pub fn set_animation_length(board: &Board, id: &str, slot: Slot, length: f64) -> Planned {
    let clip = board.at(placed(board, id)?);
    let module = animation(&clip.item, slot).map(|it| it.module.clone());
    set_animation(board, id, slot, module.as_deref(), Some(length))
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use uncut_model::ItemType;

    fn a_text(board: &Board) -> String {
        let mut clips = board.clips();
        let text = clips.find(|(_, clip)| clip.item.item_type == ItemType::Text);
        text.unwrap().1.id().to_string()
    }

    #[test]
    fn an_outline_starts_with_its_usual_width_and_goes_again() {
        let board = sample();
        let id = a_text(&board);
        let on = switch_around(&board, &id, Around::Stroke, true).unwrap();
        assert_eq!(sent(&on)[0]["set"]["style"]["stroke"]["color"], "#000000");
        let board = on.preview(&board);
        let off = switch_around(&board, &id, Around::Stroke, false).unwrap();
        assert_eq!(sent(&off)[0]["set"]["style"]["stroke"], false);
    }

    #[test]
    fn capitals_come_and_go() {
        let board = sample();
        let id = a_text(&board);
        let plan = set_letters(&board, &id, Letters::Capitals).unwrap();
        let board = plan.preview(&board);
        assert_eq!(
            Letters::of(&board, board.clip(&id).unwrap()),
            Letters::Capitals
        );
        let plan = set_letters(&board, &id, Letters::Title).unwrap();
        let board = plan.preview(&board);
        assert_eq!(
            Letters::of(&board, board.clip(&id).unwrap()),
            Letters::Title
        );
    }

    #[test]
    fn an_animation_keeps_its_length_when_it_changes() {
        let board = sample();
        let id = a_text(&board);
        let plan = set_animation(&board, &id, Slot::In, Some("rise"), Some(20.0)).unwrap();
        let board = plan.preview(&board);
        let plan = set_animation(&board, &id, Slot::In, Some("wipe"), None).unwrap();
        let now = &sent(&plan)[0]["set"]["animation"]["in"];
        assert_eq!(
            (&now["module"], &now["duration"]),
            (&json!("wipe"), &json!(20))
        );
    }
}
