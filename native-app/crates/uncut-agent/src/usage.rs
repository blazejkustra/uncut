//! How full an agent's conversation is, from what its program reports, and roughly with what.

use std::collections::HashMap;

use serde_json::Value;
use uncut_compat::number::round;
use uncut_compat::text::utf16_len;
use uncut_protocol::agent::ContextUse;

use crate::js::{patterns_in_any_case, text_at};

/// Claude Code's own prompt and tools, which Uncut can't see.
const OWN_OF_CLAUDE: f64 = 20_000.0;
const LARGE_WINDOW: f64 = 1_000_000.0;

patterns_in_any_case! {
    LARGE = r"\[1m\]";
    LARGE_MARK = r"\[1m\]$";
    DATE = r"-\d{8}(\[1m\])?$";
}

/// The windows that results have reported since Uncut started, by model.
pub type KnownWindows = HashMap<String, f64>;

/// The names a session's model has: as an answer says it, as Claude Code said at the start, and as
/// the user chose it.
#[derive(Clone, Copy, Debug, Default)]
pub struct ModelNames<'a> {
    pub answered: Option<&'a str>,
    pub started: Option<&'a str>,
    pub chosen: Option<&'a str>,
}

impl ModelNames<'_> {
    /// Without its date. The mark of the large window stays: it is another window.
    pub fn key(self) -> Option<String> {
        let names = [self.started, self.chosen, self.answered];
        let name = names.into_iter().flatten().find(|name| !name.is_empty())?;
        Some(DATE.replace(name, "$1").into_owned())
    }

    /// None when it would be a guess.
    pub fn window(self, known: &KnownWindows) -> Option<f64> {
        let is_large = |name: Option<&str>| name.is_some_and(|name| LARGE.is_match(name));
        if is_large(self.chosen) || is_large(self.started) {
            return Some(LARGE_WINDOW);
        }
        known.get(&self.key()?).copied()
    }
}

/// What one call to the model read and wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CallTokens {
    pub fresh: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub output: f64,
}

impl CallTokens {
    pub fn read(self) -> f64 {
        self.fresh + self.cache_read + self.cache_write
    }
}

/// The tokens of an answer of Claude Code itself, and the model that gave it.
pub fn answer_tokens(message: &Value) -> Option<(CallTokens, Option<&str>)> {
    if message["type"] != "assistant" || !message["parent_tool_use_id"].is_null() {
        return None;
    }
    let usage = &message["message"]["usage"];
    let steps = usage["iterations"].as_array().into_iter().flatten();
    let last = steps
        .rev()
        .find(|step| step["type"] == "message")
        .unwrap_or(usage);
    let tokens = CallTokens {
        fresh: count(&last["input_tokens"]),
        cache_read: count(&last["cache_read_input_tokens"]),
        cache_write: count(&last["cache_creation_input_tokens"]),
        output: count(&last["output_tokens"]),
    };
    (tokens.read() > 0.0).then(|| (tokens, message["message"]["model"].as_str()))
}

/// Claude Code's answer to `get_context_usage`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReportedUsage {
    pub window: Option<f64>,
    pub compact_at: Option<f64>,
    pub total: Option<f64>,
}

pub fn reported_usage(reply: &Value) -> Option<ReportedUsage> {
    let some = |value: f64| (value > 0.0).then_some(value);
    let window = some(count(&reply["rawMaxTokens"])).or(some(count(&reply["maxTokens"])));
    let compacts = reply["isAutoCompactEnabled"] == true;
    let total = some(count(&reply["totalTokens"]));
    if window.is_none() && total.is_none() {
        return None;
    }
    Some(ReportedUsage {
        window,
        compact_at: some(count(&reply["autoCompactThreshold"])).filter(|_| compacts),
        total,
    })
}

/// The window a result reports for the model, else its only one, else its largest.
pub fn result_window(result: &Value, model: Option<&str>) -> Option<f64> {
    if result["type"] != "result" {
        return None;
    }
    let models = result["modelUsage"].as_object()?.iter();
    let windows = models.map(|(name, usage)| (name.as_str(), count(&usage["contextWindow"])));
    let windows: Vec<(&str, f64)> = windows.filter(|(_, window)| *window > 0.0).collect();
    let named = model.filter(|model| !model.is_empty()).and_then(|model| {
        let bare = LARGE_MARK.replace(model, "").into_owned();
        let is_same = |name: &str| name == model || name == bare;
        let is_alike = |name: &str| name.starts_with(&bare) || bare.starts_with(name);
        let same = windows.iter().find(|(name, _)| is_same(name));
        same.or_else(|| windows.iter().find(|(name, _)| is_alike(name)))
    });
    let named = named.map(|(_, window)| *window);
    named.or_else(|| windows.iter().map(|(_, window)| *window).reduce(f64::max))
}

fn count(value: &Value) -> f64 {
    value
        .as_f64()
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or_default()
}

fn prose_tokens(length: usize) -> f64 {
    round(length as f64 / 4.0)
}

fn json_tokens(length: usize) -> f64 {
    round(length as f64 / 2.4)
}

/// The system prompt and the tools, from the lengths of Uncut's own.
pub fn system_and_tools(system_length: usize, tools_length: usize) -> f64 {
    OWN_OF_CLAUDE + prose_tokens(system_length) + json_tokens(tools_length)
}

/// What Uncut added to the user's words.
pub fn added_to_message(message: &str, prompt: &str) -> f64 {
    prose_tokens(utf16_len(message).saturating_sub(utf16_len(prompt)))
}

/// Splits what is used into its estimated parts. The conversation is the rest.
pub fn split(used: f64, system_tools: f64, message: f64) -> ContextUse {
    let system_tools = system_tools.min(used);
    let message = message.min((used - system_tools).max(0.0));
    ContextUse {
        used,
        system_tools,
        message,
        conversation: (used - system_tools - message).max(0.0),
        ..ContextUse::default()
    }
}

/// The model that Claude Code says it runs, from its first message.
pub fn started_model(message: &Value) -> Option<String> {
    Some(text_at(message, "model"))
        .filter(|model| !model.is_empty())
        .map(str::to_string)
}
