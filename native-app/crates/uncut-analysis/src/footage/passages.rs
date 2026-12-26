//! A transcript in passages that a search can answer with, and where in one the words are.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use uncut_compat::number::round;
use uncut_compat::text::{decomposed, is_white_space};

pub const PASSAGE_WORDS: usize = 40;
/// What a passage shares with the next, so that a phrase across the seam is in one of them.
pub const PASSAGE_OVERLAP: usize = 10;

static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}+").unwrap());
static BETWEEN_TERMS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());

/// Words of a transcript that are stored and found together.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    pub start: f64,
    pub end: f64,
    /// The words with a space between them.
    pub text: String,
    /// The start and the end of every word.
    pub times: Vec<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimedWord {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

pub(super) fn two_places(seconds: f64) -> f64 {
    round(seconds * 100.0) / 100.0
}

/// The search terms of a text, folded the way the index folds it.
pub fn terms_of(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let letters = decomposed(&lower);
    let folded = MARKS.replace_all(&letters, "");
    BETWEEN_TERMS
        .split(&folded)
        .filter(|term| !term.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The words of a cached transcript. One without sound has none.
pub fn words_of(transcript: &Value) -> Vec<TimedWord> {
    let words = transcript["words"].as_array();
    let words = words.into_iter().flatten().filter_map(|word| {
        let text = word["text"].as_str()?;
        Some(TimedWord {
            text: text.chars().filter(|it| !is_white_space(*it)).collect(),
            start: word["start"].as_f64()?,
            end: word["end"].as_f64()?,
        })
    });
    words.filter(|word| !word.text.is_empty()).collect()
}

pub fn speech_passages(words: &[TimedWord]) -> Vec<Passage> {
    let mut passages = Vec::new();
    let mut at = 0;
    while at < words.len() && (at == 0 || at + PASSAGE_OVERLAP < words.len()) {
        let part = &words[at..words.len().min(at + PASSAGE_WORDS)];
        passages.push(passage_of(part));
        at += PASSAGE_WORDS - PASSAGE_OVERLAP;
    }
    passages
}

fn passage_of(words: &[TimedWord]) -> Passage {
    let texts: Vec<_> = words.iter().map(|word| word.text.as_str()).collect();
    let times = words
        .iter()
        .map(|word| (two_places(word.start), two_places(word.end)));
    let times: Vec<_> = times.collect();
    Passage {
        start: times[0].0,
        end: times[times.len() - 1].1,
        text: texts.join(" "),
        times,
    }
}

/// The shortest run of words that holds every term, as its first and last word. When no run holds
/// them all, the first word that matches one.
pub fn matched_words(words: &[&str], terms: &[String]) -> Option<(usize, usize)> {
    let distinct: BTreeSet<_> = terms.iter().map(String::as_str).collect();
    let matches: Vec<BTreeSet<&str>> = words.iter().map(|word| matching(word, &distinct)).collect();
    let begins = || (0..matches.len()).filter(|at| !matches[*at].is_empty());
    let runs = begins().filter_map(|first| Some((first, end_of_run(&matches, first, &distinct)?)));
    let shortest = runs.min_by_key(|(first, last)| last - first);
    shortest.or_else(|| begins().next().map(|first| (first, first)))
}

fn matching<'a>(word: &str, terms: &BTreeSet<&'a str>) -> BTreeSet<&'a str> {
    let parts = terms_of(word);
    let is_in_word = |term: &&&str| parts.iter().any(|part| part.starts_with(**term));
    terms.iter().filter(is_in_word).copied().collect()
}

fn end_of_run(matches: &[BTreeSet<&str>], first: usize, terms: &BTreeSet<&str>) -> Option<usize> {
    let mut seen = BTreeSet::new();
    (first..matches.len()).find(|at| {
        seen.extend(matches[*at].iter().copied());
        seen.len() == terms.len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(count: usize) -> Vec<TimedWord> {
        let words = (0..count).map(|at| TimedWord {
            text: format!("w{at}"),
            start: at as f64,
            end: at as f64 + 0.5,
        });
        words.collect()
    }

    #[test]
    fn a_phrase_across_a_seam_is_in_one_passage_and_every_word_keeps_its_time() {
        let passages = speech_passages(&words(100));
        assert_eq!(passages.len(), 3);
        for passage in &passages {
            assert_eq!(passage.times.len(), passage.text.split(' ').count());
        }
        assert!(passages.iter().any(|it| it.text.contains("w39 w40")));
        assert!(passages[2].text.ends_with("w99"));
        assert_eq!((passages[1].start, passages[1].end), (30.0, 69.5));
        assert_eq!(speech_passages(&[]), []);
        assert_eq!(speech_passages(&words(40)).len(), 1);
        assert_eq!(speech_passages(&words(41)).len(), 2);
    }

    #[test]
    fn the_tightest_run_wins() {
        let found = |text: &str, terms: &str| {
            let words: Vec<_> = text.split(' ').collect();
            matched_words(&words, &terms_of(terms))
        };
        assert_eq!(found("red car and a red bus", "red bus"), Some((4, 5)));
        assert_eq!(found("red car and a red bus", "red red"), Some((0, 0)));
        assert_eq!(found("a car and a bus", "bus tram"), Some((4, 4)));
        assert_eq!(found("nothing", "else"), None);
    }

    #[test]
    fn terms_are_folded() {
        assert_eq!(terms_of("Zażółć, GĘŚLĄ!"), ["zazołc", "gesla"]);
        assert_eq!(terms_of("*:\"()"), Vec::<String>::new());
    }
}
