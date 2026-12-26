//! What the chat says when an agent stops or pauses for a usage limit, an error of its service or
//! a sign-in problem. It rests on what the agent's program itself streams. Nothing is asked of a
//! service here, and nothing is tried again: the user decides.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use serde_json::Value;

use crate::environment::KeyPlace;
use crate::js::{head, patterns_in_any_case, text_at};

patterns_in_any_case! {
    BILLING = r"credit balance is too low|insufficient credit|billing|spend limit reached|out of credits?";
    SIGNED_OUT = r"not logged in|please run \/login|run \/login|invalid api key|oauth token (has )?expired|authentication_failed";
    CODEX_SIGNED_OUT = r"401|unauthori[sz]ed|refresh token|sign in again|log ?in";
}

/// A reset further away than this isn't told.
const LONGEST_WAIT_MS: f64 = 30.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// What a turn has seen of limits so far.
#[derive(Debug, Default)]
pub struct Limits {
    /// The windows that are full, and when each opens again in seconds since 1970.
    full: BTreeMap<String, Option<f64>>,
    announced: HashSet<String>,
    pub is_rate_limited: bool,
    pub has_sign_in_failed: bool,
    pub has_billing_failed: bool,
    pub billing_words: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LimitNews {
    /// The agent's program holds the turn until the window opens again.
    Paused(String),
    Cleared,
}

/// How Claude Code was signed in. Names and places, never a key.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignIn<'a> {
    /// What Claude Code calls it.
    pub source: Option<&'a str>,
    pub key_place: Option<KeyPlace>,
}

impl SignIn<'_> {
    /// A key, and not a Claude account.
    pub fn is_key(self) -> bool {
        self.source
            .is_some_and(|source| !matches!(source, "" | "none" | "oauth"))
    }

    fn key(self) -> String {
        match (self.source.unwrap_or_default(), self.key_place) {
            ("ANTHROPIC_API_KEY", Some(KeyPlace::Settings)) => {
                "ANTHROPIC_API_KEY from Claude Code's settings (the env block of settings.json)"
                    .into()
            }
            ("ANTHROPIC_API_KEY", _) => "ANTHROPIC_API_KEY from the environment".into(),
            ("apiKeyHelper", _) => "the key from its apiKeyHelper setting".into(),
            ("/login managed key", _) => "the API key from its Anthropic Console login".into(),
            (source, _) => format!("an API key from its {source} settings"),
        }
    }

    fn way_out(self, fix: &str) -> String {
        match (self.source.unwrap_or_default(), self.key_place) {
            ("ANTHROPIC_API_KEY", Some(KeyPlace::Settings)) => {
                format!(
                    "Remove it from settings.json to use your Claude subscription, or {fix} that key."
                )
            }
            ("ANTHROPIC_API_KEY", _) => {
                format!("Unset it to use your Claude subscription, or {fix} that key.")
            }
            ("apiKeyHelper", _) => format!(
                "Remove apiKeyHelper from Claude Code's settings to use your Claude subscription, or {fix} that key."
            ),
            ("/login managed key", _) => format!(
                "Run `claude auth login` in Terminal and sign in with your Claude subscription, or {fix} that Console account's key."
            ),
            _ => format!("Remove it to use your Claude subscription, or {fix} that key."),
        }
    }

    fn no_credit(self) -> String {
        if self.source.is_none_or(str::is_empty) {
            return String::new();
        }
        if !self.is_key() {
            return "Claude Code used your Claude account sign-in (no API key), so your plan's usage or extra-usage credit ran out: check Settings, Usage on claude.ai, or wait for the limit to reset.".into();
        }
        format!(
            "Claude Code used {}, which has no credit. {}",
            self.key(),
            self.way_out("top up")
        )
    }

    fn rejected(self) -> String {
        format!(
            "Claude Code used {}, which was rejected. {}",
            self.key(),
            self.way_out("replace")
        )
    }
}

impl Limits {
    /// A `rate_limit_event` of Claude Code. News comes once for each window and reset.
    pub fn note(&mut self, info: &Value, now_ms: f64) -> Option<LimitNews> {
        let window = match text_at(info, "rateLimitType") {
            "" => "unknown",
            window => window,
        };
        let overage = text_at(info, "overageStatus");
        let is_paid_for = matches!(overage, "allowed" | "allowed_warning")
            || info["isUsingOverage"] == true
            || info["overageInUse"] == true;
        let resets_at = positive(&info["resetsAt"]);
        let status = text_at(info, "status");
        if status == "rejected" && !is_paid_for {
            self.full.insert(window.to_string(), resets_at);
            let reset = resets_at.map_or("unknown".to_string(), |at| at.to_string());
            if !self.announced.insert(format!("{window}:{reset}")) {
                return None;
            }
            let label = window_name(window).map(|name| format!("{name} "));
            return Some(LimitNews::Paused(format!(
                "Claude usage limit reached. This turn is paused until the {}limit resets{}. Wait, or press Stop and send it again later.",
                label.unwrap_or_default(),
                wait_until(resets_at, now_ms)
                    .map(|wait| format!(" in {wait}"))
                    .unwrap_or_default(),
            )));
        }
        let is_open = matches!(status, "allowed" | "allowed_warning") || is_paid_for;
        let was_full = is_open && self.full.remove(window).is_some();
        (was_full && self.full.is_empty()).then_some(LimitNews::Cleared)
    }

    /// The `error` of an assistant message of Claude Code.
    pub fn note_error(&mut self, message: &Value) {
        let error = text_at(message, "error");
        self.is_rate_limited = error == "rate_limit";
        self.has_sign_in_failed |= error == "authentication_failed";
        if error == "billing_error" {
            self.has_billing_failed = true;
            let blocks = message["message"]["content"]
                .as_array()
                .into_iter()
                .flatten();
            let words: Vec<&str> = blocks
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect();
            let words = words.join(" ");
            if !words.trim().is_empty() {
                self.billing_words = Some(head(words.trim(), 300));
            }
        }
    }

    fn latest_reset(&self) -> Option<f64> {
        let resets: Option<Vec<f64>> = self.full.values().copied().collect();
        resets?.into_iter().reduce(f64::max)
    }
}

/// Why a turn of Claude Code failed, or none when its own words say it best.
pub fn why_claude_failed(
    result: &Value,
    limits: &Limits,
    now_ms: f64,
    config_folder: Option<&Path>,
    sign_in: SignIn<'_>,
) -> Option<String> {
    let errors = result["errors"].as_array().into_iter().flatten();
    let mut said = vec![text_at(result, "result")];
    said.extend(errors.filter_map(Value::as_str));
    let said = said.join(" ");
    if limits.has_sign_in_failed || SIGNED_OUT.is_match(&said) {
        if !sign_in.is_key() {
            return Some(signed_out(config_folder));
        }
        let quoted = match said.trim() {
            "" => String::new(),
            said => format!(" (\"{}\")", head(said, 200)),
        };
        return Some(format!(
            "Claude Code's API key was rejected{quoted}. {}",
            sign_in.rejected()
        ));
    }
    let noted = limits.billing_words.as_deref();
    let billing = [noted.unwrap_or_default(), &said]
        .into_iter()
        .find(|words| BILLING.is_match(words));
    if limits.has_billing_failed || billing.is_some() {
        let words = head(billing.or(noted).unwrap_or(&said).trim(), 200);
        let words = if words.is_empty() {
            "Billing error".to_string()
        } else {
            words
        };
        let note = match sign_in.no_credit() {
            note if note.is_empty() => {
                "Check the credit of the account Claude Code signs in with.".to_string()
            }
            note => note,
        };
        return Some(format!(
            "Claude's API refused the request: \"{words}\". {note}"
        ));
    }
    let status = result["api_error_status"].as_f64();
    let reason = result["terminal_reason"].as_str();
    let has_limit = !limits.full.is_empty() || limits.is_rate_limited;
    let is_limited = reason == Some("blocking_limit")
        || has_limit
            && status.is_none_or(|status| status == 429.0)
            && reason.is_none_or(|reason| reason == "api_error");
    if is_limited {
        let wait = wait_until(limits.latest_reset(), now_ms).map(|wait| format!(" (in {wait})"));
        return Some(format!(
            "Claude usage limit reached. Send the message again once the limit resets{}.",
            wait.unwrap_or_default()
        ));
    }
    if status == Some(529.0) {
        return Some("Claude API is overloaded (529). Try again shortly.".into());
    }
    if status == Some(429.0) {
        return Some("Claude API rate limit reached. Try again later.".into());
    }
    gave_up(reason?).map(str::to_string)
}

/// Claude Code calls some failures a success.
pub fn has_failed(result: &Value) -> bool {
    result["is_error"] == true
        || matches!(result["api_error_status"].as_f64(), Some(429.0 | 529.0))
        || result["terminal_reason"]
            .as_str()
            .and_then(gave_up)
            .is_some()
}

fn signed_out(config_folder: Option<&Path>) -> String {
    let place = config_folder.map(|folder| {
        format!(
            " (CLAUDE_CONFIG_DIR is {})",
            Value::from(folder.display().to_string())
        )
    });
    format!(
        "Claude Code isn't signed in{}. Run `claude auth login` in Terminal to sign in (or set up the API key or cloud provider you use with Claude Code), then send the message again.",
        place.unwrap_or_default()
    )
}

fn window_name(window: &str) -> Option<&'static str> {
    Some(match window {
        "five_hour" => "5-hour",
        "seven_day" => "7-day",
        "seven_day_opus" => "7-day Opus",
        "seven_day_sonnet" => "7-day Sonnet",
        "seven_day_overage_included" => "7-day model",
        "overage" => "overage",
        _ => return None,
    })
}

fn gave_up(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "api_error" => "Claude gave up after repeated API errors.",
        "malformed_tool_use_exhausted" => "Claude gave up after repeated malformed tool calls.",
        "budget_exhausted" => "Claude stopped: the turn's token budget was exhausted.",
        "structured_output_retry_exhausted" => {
            "Claude could not produce the requested structured output."
        }
        "tool_deferred_unavailable" => {
            "Claude could not resume a deferred tool call: the tool is no longer available."
        }
        "turn_setup_failed" => "Claude could not start the turn.",
        "blocking_limit" => "Claude stopped: a usage limit blocked the request.",
        "rapid_refill_breaker" => {
            "Claude stopped: the context refilled too quickly after compaction."
        }
        "prompt_too_long" => "Claude stopped: the prompt exceeds the model's context window.",
        "image_error" => "Claude stopped: an image in the conversation could not be processed.",
        "model_error" => "Claude stopped: the model returned an error.",
        _ => return None,
    })
}

/// Why a turn of Codex failed, or none when its own words say it best.
pub fn why_codex_failed(error: &Value, resets_at: Option<f64>, now_ms: f64) -> Option<String> {
    let info = &error["codexErrorInfo"];
    let kind = info
        .as_str()
        .or_else(|| info.as_object()?.keys().next().map(String::as_str));
    let said = text_at(error, "message");
    let is_signed_out = SIGNED_OUT.is_match(said) || CODEX_SIGNED_OUT.is_match(said);
    if kind == Some("unauthorized") || is_signed_out {
        return Some("Codex isn't signed in, or its sign-in expired. Run `codex login` in Terminal (your ChatGPT plan, or `codex login --with-api-key` for an OpenAI API key), then send the message again.".into());
    }
    let words = match kind? {
        "usageLimitExceeded" => {
            let wait = wait_until(resets_at, now_ms).map(|wait| format!(" (in {wait})"));
            return Some(format!(
                "Codex usage limit reached. Send the message again once the limit resets{}, or switch to an API key with `codex login --with-api-key`.",
                wait.unwrap_or_default()
            ));
        }
        "rateLimitExceeded" => "OpenAI's rate limit reached. Try again later.",
        "contextWindowExceeded" => {
            "Codex stopped: the conversation is longer than the model's context window. Start a new chat."
        }
        "sessionBudgetExceeded" => "Codex stopped: this session's budget is spent.",
        "serverOverloaded" => "OpenAI's servers are overloaded. Try again shortly.",
        "internalServerError" => "OpenAI's servers had an error. Try again shortly.",
        "sandboxError" => "Codex's sandbox refused to run a command.",
        "tooManyDenials" => "Codex stopped after too many refused steps.",
        _ => return None,
    };
    Some(words.to_string())
}

/// The notice of a full window of Codex, and when it opens again in seconds since 1970.
pub fn codex_limit(limits: &Value, now_ms: f64) -> Option<(String, Option<f64>)> {
    let windows = [&limits["primary"], &limits["secondary"]];
    let windows: Vec<&Value> = windows
        .into_iter()
        .filter(|window| window.is_object())
        .collect();
    let is_full = |window: &&&Value| {
        window["usedPercent"]
            .as_f64()
            .is_some_and(|used| used >= 100.0)
    };
    let full: Vec<&Value> = windows.iter().filter(is_full).copied().collect();
    if full.is_empty() && !uncut_compat::json::is_truthy(&limits["rateLimitReachedType"]) {
        return None;
    }
    let told = if full.is_empty() { windows } else { full };
    let resets = told
        .iter()
        .filter_map(|window| positive(&window["resetsAt"]));
    let resets_at = resets.reduce(f64::max);
    let wait = wait_until(resets_at, now_ms).map(|wait| format!("; it resets in {wait}"));
    let notice = format!(
        "Codex usage limit reached{}. Wait, or press Stop and send it again later.",
        wait.unwrap_or_default()
    );
    Some((notice, resets_at))
}

fn positive(value: &Value) -> Option<f64> {
    value.as_f64().filter(|value| *value > 0.0)
}

fn wait_until(resets_at: Option<f64>, now_ms: f64) -> Option<String> {
    let wait = resets_at? * 1000.0 - now_ms;
    (wait > 0.0 && wait <= LONGEST_WAIT_MS).then(|| in_words(wait))
}

/// "2h 5m", "45m" or "3h".
fn in_words(wait_ms: f64) -> String {
    let total = (wait_ms / 60_000.0).ceil();
    let (hours, minutes) = ((total / 60.0).floor(), total % 60.0);
    match (hours, minutes) {
        (0.0, _) => format!("{total}m"),
        (_, 0.0) => format!("{hours}h"),
        _ => format!("{hours}h {minutes}m"),
    }
}
