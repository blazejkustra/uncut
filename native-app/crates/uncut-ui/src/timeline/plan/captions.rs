//! Edits of captions, planned by the core.

use serde_json::Value;
use uncut_core::captions::{CaptionsEdit, Highlight};
use uncut_model::{JsonField, Object};

use super::style::with_font_of_look;
use super::{Plan, Planned};
use crate::timeline::board::Board;

pub fn edit_captions(board: &Board, id: &str, edit: &CaptionsEdit) -> Planned {
    Ok(Plan::from(board.desk().edit_captions(id, edit)?))
}

/// Another text for a card of a translation.
pub fn translate_card(board: &Board, id: &str, language: &str, card: &str, text: &str) -> Planned {
    let texts = [(card.to_string(), text.to_string())];
    let plan = board
        .desk()
        .translate_captions(id, language, None, &texts)?;
    Ok(Plan::from(plan))
}

/// The languages in the picture, the main one first. None is the spoken one.
pub fn show_captions(board: &Board, id: &str, languages: &[Option<&str>]) -> Planned {
    Ok(Plan::from(board.desk().show_captions(id, languages)?))
}

pub fn remove_translation(board: &Board, id: &str, language: &str) -> Planned {
    Ok(Plan::from(board.desk().remove_translation(id, language)?))
}

/// Another value for how words become cards. None goes back to the usual one.
pub fn set_caption_lines(board: &Board, id: &str, key: &str, value: Option<f64>) -> Planned {
    let value = value.map_or(Value::Null, |value| value.to_value());
    let lines: Object = [(key.to_string(), value)].into_iter().collect();
    let edit = CaptionsEdit {
        lines: Some(lines),
        ..CaptionsEdit::default()
    };
    edit_captions(board, id, &edit)
}

pub fn style_captions(board: &Board, id: &str, style: &str) -> Planned {
    let plan = Plan::from(board.desk().style_captions(id, style)?);
    Ok(with_font_of_look(board, id, plan))
}

pub fn highlight_captions(board: &Board, id: &str, highlight: &Highlight) -> Planned {
    Ok(Plan::from(board.desk().highlight_captions(id, highlight)?))
}
