//! What the moves of an item can be told beside their length.

use gpui::{AnyElement, App};
use serde_json::Value as Json;

use super::rows::Items;
use crate::timeline::plan::{move_option, set_move_option};
use crate::values::{Slot, Value, animation};

const WORDS: [(&str, &str); 3] = [("pop", "Pop"), ("fade", "Fade"), ("rise", "Rise")];
/// A zoom that says nothing eases out.
const EASES: [(&str, &str); 4] = [
    ("out", "Ease out"),
    ("in", "Ease in"),
    ("inOut", "Ease in and out"),
    ("linear", "Even"),
];

impl Items<'_> {
    pub fn move_options(&self, slot: Slot, cx: &App) -> Vec<AnyElement> {
        let used = animation(self.item(), slot);
        match used.map(|used| used.module.as_str()) {
            Some("move.word-by-word") => vec![self.move_choice("Words", slot, "style", &WORDS)],
            Some("move.zoom") => vec![
                self.value(Value::ZoomSize(slot), cx),
                self.move_choice("Zoom", slot, "ease", &EASES),
            ],
            Some("move.pulse") => vec![self.value(Value::Pulse, cx)],
            Some("move.wiggle") => vec![self.value(Value::Wiggle, cx)],
            _ => Vec::new(),
        }
    }

    fn move_choice(
        &self,
        name: &'static str,
        slot: Slot,
        key: &'static str,
        of: &'static [(&str, &str)],
    ) -> AnyElement {
        self.select(
            name,
            of.iter().map(|(_, name)| *name),
            move |clip| {
                let now = move_option(&clip.item, slot, key).and_then(Json::as_str);
                let now = now.unwrap_or(of[0].0);
                of.iter().position(|(it, _)| *it == now)
            },
            move |board, id, index| set_move_option(board, id, slot, key, of[index].0.into()),
        )
    }
}
