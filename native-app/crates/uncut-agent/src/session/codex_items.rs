//! What Codex does in a turn, as the turn shows it.

use std::collections::HashMap;

use serde_json::Value;
use uncut_compat::text::trim;
use uncut_protocol::agent::{ItemKind, Turn, TurnItem};

use super::codex::{LoginShell, as_step};
use super::words::Words;
use super::writing::{Called, end_step, step};
use crate::js::text_at;

/// Places in the turn's items by the ids of Codex.
#[derive(Debug, Default)]
pub struct CodexItems {
    places: HashMap<String, usize>,
    /// The part of the thinking that was written last, by place.
    parts: HashMap<usize, f64>,
    shell: LoginShell,
}

impl CodexItems {
    pub fn of(shell: LoginShell) -> Self {
        Self {
            shell,
            ..Self::default()
        }
    }

    /// The call, when the item is one.
    pub fn on_started(&mut self, item: &Value, turn: &mut Turn, words: &Words) -> Option<Called> {
        let id = text_at(item, "id");
        let place = turn.items.len();
        if let Some(kind) = kind_of_text(item) {
            self.places.insert(id.to_string(), place);
            turn.items.push(TurnItem {
                live: Some(true),
                ..TurnItem::text(kind, text_at(item, "text"))
            });
            return None;
        }
        let (tool, input) = as_step(item, &self.shell)?;
        self.places.insert(id.to_string(), place);
        turn.items.push(step(&tool, &input, words));
        Some(Called {
            id: id.to_string(),
            place,
            tool,
            input,
        })
    }

    /// The call, when it is one that never said it started.
    pub fn on_completed(&mut self, item: &Value, turn: &mut Turn, words: &Words) -> Option<Called> {
        let place = self.places.get(text_at(item, "id")).copied();
        if let Some(kind) = kind_of_text(item) {
            settle_text(kind, item, place, turn);
            return None;
        }
        let (tool, input) = as_step(item, &self.shell)?;
        let late = match place {
            Some(_) => None,
            None => self.on_started(item, turn, words),
        };
        let place = place.or(late.as_ref().map(|call| call.place))?;
        let shown = turn.items.get_mut(place)?;
        shown.text = words.done(&tool, &input);
        end_step(shown, &answer_of(item), has_failed(item));
        late
    }

    /// False when it belongs to nothing that is shown.
    pub fn on_text(&mut self, params: &Value, turn: &mut Turn) -> bool {
        let place = self.places.get(text_at(params, "itemId")).copied();
        let item = place.and_then(|place| Some((place, turn.items.get_mut(place)?)));
        let (Some((place, item)), Some(text)) = (item, params["delta"].as_str()) else {
            return false;
        };
        let part = params["summaryIndex"].as_f64().unwrap_or_default();
        let last = self.parts.insert(place, part);
        if part > 0.0 && last != Some(part) && !item.text.ends_with("\n\n") {
            item.text += "\n\n";
        }
        item.text += text;
        true
    }
}

fn kind_of_text(item: &Value) -> Option<ItemKind> {
    match text_at(item, "type") {
        "agentMessage" => Some(ItemKind::Text),
        "reasoning" => Some(ItemKind::Thinking),
        _ => None,
    }
}

fn settle_text(kind: ItemKind, item: &Value, place: Option<usize>, turn: &mut Turn) {
    let parts = |key: &str| {
        let parts = item[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        parts.collect::<Vec<_>>().join("\n\n")
    };
    let text = match kind {
        ItemKind::Text => text_at(item, "text").to_string(),
        _ if item["summary"]
            .as_array()
            .is_some_and(|parts| !parts.is_empty()) =>
        {
            parts("summary")
        }
        _ => parts("content"),
    };
    let text = trim(&text);
    if let Some(shown) = place.and_then(|place| turn.items.get_mut(place)) {
        if !text.is_empty() {
            shown.text = text.to_string();
        }
        shown.live = None;
    } else if !text.is_empty() {
        turn.items.push(TurnItem::text(kind, text));
    }
}

fn has_failed(item: &Value) -> bool {
    let has_bad_code = item["exitCode"].as_f64().is_some_and(|code| code != 0.0);
    matches!(text_at(item, "status"), "failed" | "declined")
        || (item["type"] == "commandExecution" && has_bad_code)
}

fn answer_of(item: &Value) -> String {
    match text_at(item, "type") {
        "commandExecution" => text_at(item, "aggregatedOutput").to_string(),
        "mcpToolCall" => match text_at(&item["error"], "message") {
            "" => super::writing::result_text(&item["result"]["content"]),
            error => error.to_string(),
        },
        _ => String::new(),
    }
}
