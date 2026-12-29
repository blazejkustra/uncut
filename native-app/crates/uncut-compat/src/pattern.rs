use std::iter::Peekable;
use std::str::Chars;

use regex::RegexBuilder;
pub use regex::{Captures, Regex};

const DIGIT: &str = "[0-9]";
const NOT_DIGIT: &str = "[^0-9]";
const WORD: &str = "[0-9A-Za-z_]";
const NOT_WORD: &str = "[^0-9A-Za-z_]";
const SPACE: &str = r"[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";
const NOT_SPACE: &str = r"[^\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";
const NOT_LINE_END: &str = r"[^\n\r\u{2028}\u{2029}]";

#[derive(Debug, thiserror::Error)]
pub enum PatternError {
    #[error("the pattern {pattern:?} uses {what}, which has no translation")]
    Unsupported { pattern: String, what: &'static str },
    #[error("the pattern {pattern:?} can't be read: {source}")]
    Invalid {
        pattern: String,
        #[source]
        source: Box<regex::Error>,
    },
}

/// `new RegExp(pattern, "u")`. Look-around and references to groups are errors.
pub fn compile(pattern: &str) -> Result<Regex, PatternError> {
    build(pattern, false)
}

/// `new RegExp(pattern, "iu")`.
pub fn compile_ignoring_case(pattern: &str) -> Result<Regex, PatternError> {
    build(pattern, true)
}

fn build(pattern: &str, ignore_case: bool) -> Result<Regex, PatternError> {
    let translated = translate(pattern).map_err(|what| PatternError::Unsupported {
        pattern: pattern.to_string(),
        what,
    })?;
    RegexBuilder::new(&translated)
        .case_insensitive(ignore_case)
        .build()
        .map_err(|source| PatternError::Invalid {
            pattern: pattern.to_string(),
            source: Box::new(source),
        })
}

fn translate(pattern: &str) -> Result<String, &'static str> {
    let mut translated = String::with_capacity(pattern.len());
    let mut characters = pattern.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\\' => translate_escape(&mut characters, &mut translated),
            '[' => translate_class(&mut characters, &mut translated)?,
            '.' => translated.push_str(NOT_LINE_END),
            other => translated.push(other),
        }
    }
    Ok(translated)
}

fn translate_escape(characters: &mut Peekable<Chars>, translated: &mut String) {
    match characters.next() {
        Some('b') => translated.push_str(r"(?-u:\b)"),
        Some(escaped) => push_escape(escaped, translated),
        None => translated.push('\\'),
    }
}

fn push_escape(escaped: char, translated: &mut String) {
    match escaped {
        'd' => translated.push_str(DIGIT),
        'D' => translated.push_str(NOT_DIGIT),
        'w' => translated.push_str(WORD),
        'W' => translated.push_str(NOT_WORD),
        's' => translated.push_str(SPACE),
        'S' => translated.push_str(NOT_SPACE),
        other => {
            translated.push('\\');
            translated.push(other);
        }
    }
}

fn translate_class(
    characters: &mut Peekable<Chars>,
    translated: &mut String,
) -> Result<(), &'static str> {
    translated.push('[');
    if characters.next_if_eq(&'^').is_some() {
        translated.push('^');
    }
    if characters.peek() == Some(&']') {
        return Err("an empty class");
    }
    while let Some(character) = characters.next() {
        match character {
            ']' => {
                translated.push(']');
                return Ok(());
            }
            '\\' => match characters.next() {
                Some('b') => translated.push_str(r"\x08"),
                Some(escaped) => push_escape(escaped, translated),
                None => return Err("an unfinished class"),
            },
            '-' if characters.peek() == Some(&'-') => return Err("a range that ends with -"),
            '[' | '&' | '~' => {
                translated.push('\\');
                translated.push(character);
            }
            other => translated.push(other),
        }
    }
    Err("an unfinished class")
}
