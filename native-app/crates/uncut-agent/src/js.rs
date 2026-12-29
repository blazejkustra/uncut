//! Small things of JavaScript that the rules of the TypeScript app rest on.

use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::pattern::{self, Regex};
use uncut_compat::text::utf16_len;

pub type Pattern = LazyLock<Regex>;

/// A pattern of this crate, written as JavaScript reads it.
pub fn pattern(text: &str) -> Regex {
    pattern::compile(text).unwrap_or_else(|error| panic!("{error}"))
}

/// The same with the flag `i`.
pub fn pattern_in_any_case(text: &str) -> Regex {
    pattern::compile_ignoring_case(text).unwrap_or_else(|error| panic!("{error}"))
}

macro_rules! patterns {
    ($($name:ident = $text:expr;)*) => {
        $(static $name: $crate::js::Pattern = std::sync::LazyLock::new(|| $crate::js::pattern($text));)*
    };
}

macro_rules! patterns_in_any_case {
    ($($name:ident = $text:expr;)*) => {
        $(static $name: $crate::js::Pattern =
            std::sync::LazyLock::new(|| $crate::js::pattern_in_any_case($text));)*
    };
}

pub(crate) use {patterns, patterns_in_any_case};

/// `text.slice(0, length)`. Half of a surrogate pair at the cut becomes U+FFFD.
pub fn head(text: &str, length: usize) -> String {
    if text.len() <= length {
        return text.to_string();
    }
    let units: Vec<u16> = text.encode_utf16().take(length).collect();
    String::from_utf16_lossy(&units)
}

/// The text, or its beginning and "..." when it is longer than `length`.
pub fn cut(text: &str, length: usize) -> String {
    if utf16_len(text) <= length {
        return text.to_string();
    }
    head(text, length.saturating_sub(3)) + "..."
}

/// The text at a key, or none when something else is there.
pub fn text_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}
