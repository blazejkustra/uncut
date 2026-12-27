//! What the moves of an item can be told beside their length.

use serde_json::Value as Json;
use uncut_model::{Item, JsonField as _};

use super::super::board::Board;
use super::item::{one, set_item};
use super::{Planned, placed};
use crate::values::{Slot, animation};

pub fn move_option<'a>(item: &'a Item, slot: Slot, key: &str) -> Option<&'a Json> {
    animation(item, slot)?.params.as_ref()?.get(key)
}

pub fn set_move_option(board: &Board, id: &str, slot: Slot, key: &str, value: Json) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut slots = clip.item.animation.clone().unwrap_or_default();
    let used = slots
        .get_mut(slot.key())
        .ok_or("There is no animation any more.")?;
    let params = used.params.get_or_insert_default();
    params.insert(key.to_string(), value);
    let summary = format!("Animation of {}", clip.name);
    set_item(board, id, one("animation", slots.to_value()), summary)
}
