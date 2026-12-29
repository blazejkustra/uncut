//! What whisper.cpp writes, as words.

use serde_json::Value;
use uncut_compat::{json, text};
use uncut_core::transcript::Quiet;

use super::speech::{Heard, Segment, Word};
use crate::job::AnalysisError;
use crate::loudness::to_millisecond;

const UNREADABLE: &str = "whisper-cli wrote a transcript Uncut can't read.";

/// The words of whisper's full JSON, within `length` seconds.
///
/// A piece that begins with a space begins a word, and the others belong to the word before. A word
/// ends with its last letters: whisper times punctuation where the next word begins, so it would
/// take the pause with it.
pub(super) fn read_answer(bytes: &[u8], length: Option<f64>) -> Result<Heard, AnalysisError> {
    // A letter may be cut in half between two pieces, so the text isn't UTF-8 yet.
    let characters = bytes.iter().map(|byte| char::from(*byte));
    let text: String = characters.filter(|c| !is_stray(*c)).collect();
    let answer = json::parse(&text).map_err(|_| AnalysisError::failed(UNREADABLE))?;

    let mut reader = Reader {
        length: length.unwrap_or(f64::INFINITY),
        last_start: 0.0,
        heard: Heard::default(),
    };
    let segments = answer["transcription"].as_array();
    for segment in segments.into_iter().flatten() {
        reader.read(segment);
    }
    let language = answer["result"]["language"].as_str();
    let language = language.filter(|language| !language.is_empty());
    reader.heard.language = language.map(str::to_owned);
    Ok(reader.heard)
}

/// A control character, which JSON doesn't allow inside a text.
fn is_stray(character: char) -> bool {
    character < ' ' && !matches!(character, '\t' | '\n' | '\r')
}

fn decoded(bytes: &str) -> String {
    let bytes: Vec<u8> = bytes.chars().map(|byte| byte as u32 as u8).collect();
    text::trim(&String::from_utf8_lossy(&bytes)).to_owned()
}

/// `[_BEG_]`, `[_TT_123]`, and `<|endoftext|>` of the models that only know English.
fn is_special(piece: &str) -> bool {
    let inside = |open, close| piece.strip_prefix(open)?.strip_suffix(close);
    let name = inside("[_", "]").or_else(|| inside("<|", "|>"));
    name.is_some_and(|name| {
        let mut characters = name.chars();
        characters.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// A byte that isn't ASCII is a part of a letter.
fn is_punctuation(piece: &str) -> bool {
    let is_mark = |character: char| character == ' ' || character.is_ascii_punctuation();
    !piece.is_empty() && piece.chars().all(is_mark)
}

/// `[BLANK_AUDIO]`, `(music)`, `*laughs*`, `♪`.
fn is_annotation(text: &str) -> bool {
    let is_inside = |open: char, close: char| {
        let inner = text.strip_prefix(open);
        let inner = inner.and_then(|inner| inner.strip_suffix(close));
        inner.is_some_and(|inner| !inner.contains(close))
    };
    is_inside('[', ']')
        || is_inside('(', ')')
        || is_inside('*', '*')
        || text.chars().all(|character| character == '♪')
}

/// Whether an annotation of several words begins here. `(3` and `3)` are speech.
fn opens_annotation(text: &str) -> bool {
    let after = text.strip_prefix('(').unwrap_or(text);
    text.starts_with(['[', '(', '*']) && !after.starts_with(|c: char| c.is_ascii_digit())
}

struct Pieces {
    bytes: String,
    start: f64,
    end: Option<f64>,
    sureness: f64,
    moments: Option<(f64, f64)>,
}

fn pieces_of(segment: &Value) -> Vec<Pieces> {
    let mut words: Vec<Pieces> = Vec::new();
    for token in segment["tokens"].as_array().into_iter().flatten() {
        let offsets = &token["offsets"];
        let (Some(piece), Some(from), Some(to)) = (
            token["text"].as_str(),
            offsets["from"].as_f64(),
            offsets["to"].as_f64(),
        ) else {
            continue;
        };
        if is_special(piece) {
            continue;
        }
        let has_letters = !is_punctuation(piece);
        let sureness = token["p"].as_f64().filter(|_| has_letters).unwrap_or(1.0);
        let end = has_letters.then_some(to / 1000.0);
        let moment = token["t_dtw"].as_f64().map(|moment| moment / 100.0);
        let moment = moment.filter(|moment| has_letters && *moment >= 0.0);
        match words.last_mut() {
            Some(word) if !piece.starts_with(' ') => {
                word.bytes.push_str(piece);
                word.end = end.or(word.end);
                word.sureness = word.sureness.min(sureness);
                if let Some(moment) = moment {
                    let first = word.moments.map_or(moment, |(first, _)| first);
                    word.moments = Some((first, moment));
                }
            }
            _ => words.push(Pieces {
                bytes: piece.to_owned(),
                start: from / 1000.0,
                end,
                sureness,
                moments: moment.map(|moment| (moment, moment)),
            }),
        }
    }
    words
}

struct Reader {
    length: f64,
    last_start: f64,
    heard: Heard,
}

impl Reader {
    fn within(&self, seconds: f64) -> f64 {
        seconds.min(self.length).max(0.0)
    }

    fn read(&mut self, segment: &Value) {
        let text = decoded(segment["text"].as_str().unwrap_or_default());
        if text.is_empty() || is_annotation(&text) {
            return;
        }
        let first = self.heard.words.len();
        let mut is_annotated = false;
        for pieces in pieces_of(segment) {
            let text = decoded(&pieces.bytes);
            if text.is_empty() {
                continue;
            }
            if is_annotated || opens_annotation(&text) {
                is_annotated = !text.ends_with([']', ')', '*']);
            } else if !is_punctuation(&pieces.bytes) && text != "♪" {
                self.add(text, &pieces);
            }
        }
        let end = self.heard.words.len();
        if end > first {
            let at = |edge: &str| {
                let milliseconds = segment["offsets"][edge].as_f64().unwrap_or_default();
                to_millisecond(self.within(milliseconds / 1000.0))
            };
            self.heard.segments.push(Segment {
                start: at("from"),
                end: at("to"),
                text,
                words: (first, end),
            });
        }
    }

    fn add(&mut self, text: String, pieces: &Pieces) {
        let start = self.within(pieces.start).max(self.last_start);
        let end = self.within(pieces.end.unwrap_or(pieces.start)).max(start);
        self.last_start = start;
        self.heard.words.push(Word {
            text,
            start: to_millisecond(start),
            end: to_millisecond(end),
            sureness: to_millisecond(pieces.sureness),
            moments: pieces.moments,
            quiet: Quiet::default(),
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn token(text: &str, from: u32, to: u32, p: f64) -> Value {
        json!({ "text": text, "offsets": { "from": from, "to": to }, "p": p })
    }

    fn segment(text: &str, tokens: &[Value]) -> Value {
        json!({ "offsets": { "from": 0, "to": 2000 }, "text": text, "tokens": tokens })
    }

    /// As whisper writes it: every byte of a text is one character of the JSON.
    fn bytes_of(answer: &Value) -> Vec<u8> {
        let text = answer.to_string();
        text.chars().map(|c| c as u32 as u8).collect()
    }

    #[test]
    fn pieces_become_words_and_a_letter_cut_in_half_is_whole() {
        let tokens = [
            token("[_BEG_]", 0, 0, 0.9),
            token(" za", 100, 300, 0.9),
            token("\u{c5}", 300, 350, 0.5),
            token("\u{bc}", 350, 400, 0.8),
            token(",", 900, 950, 0.1),
            token(" [laughs", 900, 950, 0.9),
            token(" aloud]", 950, 990, 0.9),
            token(" (3", 1000, 1200, 0.7),
            token(" -", 1200, 1300, 0.7),
            token(" end", 1300, 9000, 0.7),
            token("<|endoftext|>", 9000, 9000, 0.9),
        ];
        let answer = json!({
            "result": { "language": "pl" },
            "transcription": [
                segment(" [BLANK_AUDIO]", &[token(" [BLANK", 0, 10, 0.9)]),
                segment(" za\u{c5}\u{bc}, (3 - end", &tokens),
            ],
        });
        let heard = read_answer(&bytes_of(&answer), Some(1.8)).unwrap();
        let word = |text: &str, start, end, sureness| Word {
            text: text.to_owned(),
            start,
            end,
            sureness,
            moments: None,
            quiet: Quiet::default(),
        };
        let expected = [
            word("zaż,", 0.1, 0.4, 0.5),
            word("(3", 1.0, 1.2, 0.7),
            word("end", 1.3, 1.8, 0.7),
        ];
        assert_eq!(heard.words, expected);
        assert_eq!(heard.language.as_deref(), Some("pl"));
        assert_eq!(heard.segments.len(), 1);
        assert_eq!(heard.segments[0].text, "zaż, (3 - end");
        assert_eq!(
            (heard.segments[0].end, heard.segments[0].words),
            (1.8, (0, 3))
        );
        assert!(read_answer(b"{\"transcription\": [", None).is_err());
    }
}
