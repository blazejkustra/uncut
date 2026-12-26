//! The answer Claude Code is writing, as its turn shows it: text, thinking and steps appear while
//! they are written, and the whole message replaces what was streamed of it.

use std::collections::HashMap;

use serde_json::Value;
use uncut_compat::text::{trim, utf16_len};
use uncut_protocol::agent::{ItemKind, StepStatus, Turn, TurnItem};

use super::words::Words;
use crate::chat::LONGEST_RESULT;
use crate::js::{cut, text_at};
use crate::labels::arrived_fields;

const LONGEST_INPUT: usize = 400_000;
const LONGEST_ERROR: usize = 600;
const NO_REASON: &str = "The tool reported an error.";

/// Uncut's tools as Claude Code names them.
const PREFIX: &str = "mcp__uncut__";

pub fn short_name(tool: &str) -> &str {
    tool.strip_prefix(PREFIX).unwrap_or(tool)
}

/// Uncut's own tools have names in lower case.
pub fn is_uncuts(tool: &str) -> bool {
    tool.starts_with(|first: char| first.is_ascii_lowercase())
}

#[derive(Debug, Default)]
pub struct Writing {
    /// Places in the turn's items by the ids of the calls.
    steps: HashMap<String, usize>,
    message: String,
    /// Places of the blocks of the message that is written now.
    blocks: HashMap<u64, usize>,
    /// What was streamed of each message.
    streamed: HashMap<String, Vec<Streamed>>,
    inputs: HashMap<u64, Input>,
}

#[derive(Debug)]
struct Streamed {
    kind: ItemKind,
    place: usize,
    is_replaced: bool,
}

/// What a call is made with, as far as it has arrived.
#[derive(Debug)]
struct Input {
    place: usize,
    tool: String,
    json: String,
    shown: String,
}

/// A call that is whole.
#[derive(Clone, Debug)]
pub struct Called {
    pub id: String,
    pub place: usize,
    pub tool: String,
    pub input: Value,
}

impl Writing {
    /// False when there is nothing new to show.
    pub fn on_event(&mut self, event: &Value, turn: &mut Turn, words: &Words) -> bool {
        let index = event["index"].as_u64().unwrap_or_default();
        match text_at(event, "type") {
            "message_start" => self.start_message(event, turn),
            "content_block_start" => {
                return self.start_block(index, &event["content_block"], turn, words);
            }
            "content_block_delta" => return self.add(index, &event["delta"], turn, words),
            "content_block_stop" => {
                let item = self
                    .blocks
                    .get(&index)
                    .and_then(|place| turn.items.get_mut(*place));
                return item.is_some_and(|item| item.live.take().is_some());
            }
            _ => {}
        }
        false
    }

    fn start_message(&mut self, event: &Value, turn: &Turn) {
        let id = event["message"]["id"].as_str().map(str::to_string);
        self.message = id.unwrap_or_else(|| format!("msg-{}", turn.items.len()));
        self.blocks.clear();
        self.inputs.clear();
    }

    fn start_block(&mut self, index: u64, block: &Value, turn: &mut Turn, words: &Words) -> bool {
        let place = turn.items.len();
        let kind = match text_at(block, "type") {
            "text" => ItemKind::Text,
            "thinking" => ItemKind::Thinking,
            "tool_use" => return self.start_call(index, block, turn, words),
            _ => return false,
        };
        self.blocks.insert(index, place);
        let streamed = self.streamed.entry(self.message.clone()).or_default();
        streamed.push(Streamed {
            kind,
            place,
            is_replaced: false,
        });
        let text = block["text"]
            .as_str()
            .or(block["thinking"].as_str())
            .unwrap_or_default();
        turn.items.push(TurnItem {
            live: Some(true),
            ..TurnItem::text(kind, text)
        });
        true
    }

    /// The step is there as soon as the call begins. Its words follow the input.
    fn start_call(&mut self, index: u64, block: &Value, turn: &mut Turn, words: &Words) -> bool {
        let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str()) else {
            return false;
        };
        let place = turn.items.len();
        let tool = short_name(name).to_string();
        let nothing = Value::Object(serde_json::Map::new());
        turn.items.push(step(&tool, &nothing, words));
        self.steps.insert(id.to_string(), place);
        let input = Input {
            place,
            tool,
            json: String::new(),
            shown: String::new(),
        };
        self.inputs.insert(index, input);
        true
    }

    fn add(&mut self, index: u64, delta: &Value, turn: &mut Turn, words: &Words) -> bool {
        if delta["type"] == "input_json_delta" {
            return self.add_input(index, text_at(delta, "partial_json"), turn, words);
        }
        let added = match text_at(delta, "type") {
            "text_delta" => delta["text"].as_str(),
            "thinking_delta" => delta["thinking"].as_str(),
            _ => None,
        };
        let item = self
            .blocks
            .get(&index)
            .and_then(|place| turn.items.get_mut(*place));
        let (Some(added), Some(item)) = (added, item) else {
            return false;
        };
        item.text += added;
        true
    }

    fn add_input(&mut self, index: u64, json: &str, turn: &mut Turn, words: &Words) -> bool {
        let Some(input) = self.inputs.get_mut(&index) else {
            return false;
        };
        if json.is_empty() || input.json.len() > LONGEST_INPUT {
            return false;
        }
        input.json += json;
        let item = turn
            .items
            .get_mut(input.place)
            .filter(|item| item.is_running());
        let Some(item) = item else {
            return false;
        };
        let doing = words.doing(&input.tool, &arrived_fields(&input.json));
        if doing == input.shown {
            return false;
        }
        input.shown.clone_from(&doing);
        item.doing = Some(doing);
        true
    }

    /// A whole message. The calls in it.
    pub fn on_message(&mut self, message: &Value, turn: &mut Turn, words: &Words) -> Vec<Called> {
        let id = text_at(message, "id");
        let mut calls = Vec::new();
        for block in message["content"].as_array().into_iter().flatten() {
            match text_at(block, "type") {
                "text" => self.settle(id, ItemKind::Text, trim(text_at(block, "text")), turn),
                "thinking" => {
                    self.settle(
                        id,
                        ItemKind::Thinking,
                        trim(text_at(block, "thinking")),
                        turn,
                    );
                }
                "tool_use" => calls.extend(self.settle_call(block, turn, words)),
                _ => {}
            }
        }
        calls
    }

    /// Words that the turn shows already aren't added again.
    fn settle(&mut self, message: &str, kind: ItemKind, text: &str, turn: &mut Turn) {
        let streamed = self.streamed.get_mut(message).into_iter().flatten();
        let place = streamed
            .into_iter()
            .find(|streamed| streamed.kind == kind && !streamed.is_replaced);
        if let Some(streamed) = place {
            streamed.is_replaced = true;
            let item = &mut turn.items[streamed.place];
            if kind == ItemKind::Text || !text.is_empty() {
                item.text = text.to_string();
            }
            item.live = None;
            return;
        }
        let is_shown = turn.items.iter().any(|item| {
            let is_settled = kind == ItemKind::Thinking || item.live.is_none();
            item.kind == kind && is_settled && trim(&item.text) == text
        });
        if !text.is_empty() && !is_shown {
            turn.items.push(TurnItem::text(kind, text));
        }
    }

    fn settle_call(&mut self, block: &Value, turn: &mut Turn, words: &Words) -> Option<Called> {
        let tool = short_name(block["name"].as_str()?).to_string();
        let id = text_at(block, "id").to_string();
        let input = &block["input"];
        let place = match self.steps.get(&id) {
            Some(place) => {
                let item = &mut turn.items[*place];
                item.text = words.done(&tool, input);
                if item.is_running() {
                    item.doing = Some(words.doing(&tool, input));
                }
                *place
            }
            None => {
                turn.items.push(step(&tool, input, words));
                self.steps.insert(id.clone(), turn.items.len() - 1);
                turn.items.len() - 1
            }
        };
        Some(Called {
            id,
            place,
            tool,
            input: input.clone(),
        })
    }

    /// The answer to a call.
    pub fn on_result(&mut self, result: &Value, turn: &mut Turn) {
        let place = self.steps.get(text_at(result, "tool_use_id"));
        let Some(item) = place.and_then(|place| turn.items.get_mut(*place)) else {
            return;
        };
        let said = result_text(&result["content"]);
        let has_failed = uncut_compat::json::is_truthy(&result["is_error"]);
        end_step(item, &said, has_failed);
    }
}

pub fn step(tool: &str, input: &Value, words: &Words) -> TurnItem {
    TurnItem {
        tool: Some(tool.to_string()),
        status: Some(StepStatus::Running),
        doing: Some(words.doing(tool, input)),
        ..TurnItem::text(ItemKind::Step, words.done(tool, input))
    }
}

/// A failed step says why. Answers are kept of the agent's own tools only.
pub fn end_step(item: &mut TurnItem, said: &str, has_failed: bool) {
    item.doing = None;
    if has_failed {
        item.status = Some(StepStatus::Error);
        let why = said
            .replace("<tool_use_error>", "")
            .replace("</tool_use_error>", "");
        let why = trim(&why);
        item.error = Some(match why.is_empty() {
            true => NO_REASON.to_string(),
            false => cut(why, LONGEST_ERROR),
        });
        return;
    }
    item.status = Some(StepStatus::Done);
    let is_own = item.tool.as_deref().is_some_and(|tool| !is_uncuts(tool));
    if is_own && !trim(said).is_empty() {
        item.result = Some(cut(said, LONGEST_RESULT));
    }
}

/// The words of a tool's answer, without its pictures.
pub fn result_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_string();
    }
    let blocks = content.as_array().into_iter().flatten();
    let texts = blocks
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str());
    texts.collect::<Vec<_>>().join("\n")
}

/// Leaves nothing unfinished in a turn that ended: blocks without words go, and the edits keep
/// pointing at their steps.
pub fn settle_items(turn: &mut Turn, ended: StepStatus) {
    for item in &mut turn.items {
        if item.is_running() {
            item.status = Some(ended);
        }
        item.live = None;
        item.doing = None;
        if item.kind != ItemKind::Step {
            item.text = trim(&item.text).to_string();
        }
    }
    let is_empty = |item: &TurnItem| {
        matches!(item.kind, ItemKind::Text | ItemKind::Thinking) && item.text.is_empty()
    };
    for place in (0..turn.items.len()).rev() {
        if !is_empty(&turn.items[place]) {
            continue;
        }
        turn.items.remove(place);
        for at in turn.edits.iter_mut().filter_map(|edit| edit.at.as_mut()) {
            if *at > place {
                *at -= 1;
            }
        }
    }
}

/// Texts like secrets: letters and digits together, 20 characters and more.
pub fn secrets_in(text: &str) -> impl Iterator<Item = &str> {
    let is_part = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, '_' | '+' | '/' | '=' | '-')
    };
    let runs = text.split(move |character| !is_part(character));
    runs.filter(|run| {
        utf16_len(run) >= 20
            && run.bytes().any(|byte| byte.is_ascii_digit())
            && run.bytes().any(|byte| byte.is_ascii_alphabetic())
    })
}
