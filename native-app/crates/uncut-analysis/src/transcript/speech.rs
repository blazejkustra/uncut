//! Words with their times, as they go into the cache.

use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_core::transcript::Quiet;

use crate::loudness::to_millisecond;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Seconds of the file.
    pub start: f64,
    pub end: f64,
    /// How sure the model is, from 0 to 1: of the least sure piece of the word.
    pub sureness: f64,
    /// Moments inside its first and its last letters, when the model tells them.
    pub moments: Option<(f64, f64)>,
    pub quiet: Quiet,
}

/// A sentence, or a part of one.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// Its first word and the one after its last.
    pub words: (usize, usize),
}

/// What a speech model heard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// `en`, `pl`.
    pub language: Option<String>,
    pub segments: Vec<Segment>,
    pub words: Vec<Word>,
}

impl Heard {
    pub(super) fn nothing(self) -> Self {
        Self {
            language: self.language,
            ..Self::default()
        }
    }
}

pub(super) fn words_text(words: &[Word]) -> String {
    let texts: Vec<_> = words.iter().map(|word| word.text.as_str()).collect();
    texts.join(" ")
}

/// The words as they are stored. Those that were placed by the sound say so with `q`.
pub(super) fn words_value(words: &[Word], are_placed: bool) -> Value {
    let word = |word: &Word| {
        let mut value = json!({
            "text": word.text,
            "start": number(word.start),
            "end": number(word.end),
            "p": number(word.sureness),
        });
        if are_placed {
            value["q"] = word.quiet.to_stored().into();
        }
        value
    };
    words.iter().map(word).collect()
}

pub(super) fn segment_value(segment: &Segment) -> Map<String, Value> {
    let mut value = Map::new();
    value.insert("start".to_owned(), number(segment.start));
    value.insert("end".to_owned(), number(segment.end));
    value.insert("text".to_owned(), segment.text.clone().into());
    let words = json!([segment.words.0, segment.words.1]);
    value.insert("words".to_owned(), words);
    value
}

/// Keeps a time within a sound of this length.
pub(super) fn within(seconds: f64, length: f64) -> f64 {
    to_millisecond(seconds.max(0.0).min(length))
}
