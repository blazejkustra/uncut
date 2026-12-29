//! What to believe of a phrase's answer. A model that hears a breath says "Thank you.", and one
//! that loses its way says the same line over and over.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use uncut_compat::pattern::{self, Regex};
use uncut_compat::text::is_white_space;

use super::speech::{Heard, Segment, Word, within, words_text};

/// A line said this often in one phrase is said once.
const REPEATED_LINES: usize = 3;
/// So are the same 2 to 6 words, this often in a row.
const REPEATED_RUNS: usize = 4;
const RUN_LENGTHS: Range<usize> = 2..7;
/// Nobody says more words a second.
const MOST_WORDS: f64 = 7.0;

/// What whisper says to noise. It's believed when it's sure of it.
const NOISE_ANSWERS: [&str; 7] = [
    "thank you",
    "thanks",
    "thanks for watching",
    "thank you for watching",
    "you",
    "bye",
    "bye bye",
];

static NOT_SPOKEN: LazyLock<Regex> =
    LazyLock::new(|| pattern::compile(r"[^\p{L}\p{N}\s]").expect("a fixed pattern compiles"));

/// Why a part of an answer was left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    Repeats,
    Outside,
    TooManyWords,
    Noise,
}

impl Doubt {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Repeats => "repeats",
            Self::Outside => "outside",
            Self::TooManyWords => "too-many-words",
            Self::Noise => "noise",
        }
    }
}

/// Only the letters and digits, in lower case, with one space between words.
pub(super) fn plain(text: &str) -> String {
    let lower = text.to_lowercase();
    let spoken = NOT_SPOKEN.replace_all(&lower, "");
    let words = spoken.split(is_white_space);
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

/// What can be believed of the answer for a phrase of so many seconds.
pub(super) fn believed(heard: Heard, seconds: f64) -> (Heard, Option<Doubt>) {
    let mut doubt = None;
    let mut out: HashSet<usize> = outside(&heard.words, seconds).collect();
    if !out.is_empty() {
        doubt = Some(Doubt::Outside);
    }
    for index in repeated_lines(&heard.segments) {
        out.insert(index);
        doubt = Some(Doubt::Repeats);
    }
    let loops = repeated_runs(&heard.words, &out);
    if !loops.is_empty() {
        out.extend(loops);
        doubt = Some(Doubt::Repeats);
    }
    let heard = without(heard, &out);
    if heard.words.len() as f64 > MOST_WORDS * seconds.max(0.5) {
        return (heard.nothing(), Some(Doubt::TooManyWords));
    }
    if is_noise(&heard.words) {
        return (heard.nothing(), Some(Doubt::Noise));
    }
    (kept_within(heard, seconds), doubt)
}

fn outside(words: &[Word], seconds: f64) -> impl Iterator<Item = usize> {
    let is_outside = move |word: &Word| word.start >= seconds || word.end < 0.0;
    words
        .iter()
        .enumerate()
        .filter(move |(_, word)| is_outside(word))
        .map(|(index, _)| index)
}

/// The words of every line that was said too often, but for its first time.
fn repeated_lines(segments: &[Segment]) -> Vec<usize> {
    let lines: Vec<String> = segments
        .iter()
        .map(|segment| plain(&segment.text))
        .collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for line in &lines {
        *counts.entry(line).or_default() += 1;
    }
    let mut said: HashSet<&str> = HashSet::new();
    let mut repeated = Vec::new();
    for (line, segment) in lines.iter().zip(segments) {
        if counts[line.as_str()] >= REPEATED_LINES && !said.insert(line) {
            repeated.extend(segment.words.0..segment.words.1);
        }
    }
    repeated
}

/// The words of every run that is said over and over, but for its first time.
fn repeated_runs(words: &[Word], out: &HashSet<usize>) -> Vec<usize> {
    let mut left: Vec<(usize, String)> = words
        .iter()
        .enumerate()
        .filter(|(index, _)| !out.contains(index))
        .map(|(index, word)| (index, plain(&word.text)))
        .collect();
    let mut repeated = Vec::new();
    while let Some(copies) = first_loop(&left) {
        repeated.extend(left.drain(copies).map(|(index, _)| index));
    }
    repeated
}

/// Where the copies of a run are, without the first.
fn first_loop(words: &[(usize, String)]) -> Option<Range<usize>> {
    let said = |range: Range<usize>| {
        let words: Vec<_> = words[range].iter().map(|(_, word)| word.as_str()).collect();
        words.join(" ")
    };
    for length in RUN_LENGTHS {
        let last_start = words.len().checked_sub(length * REPEATED_RUNS);
        for start in 0..last_start.map_or(0, |last| last + 1) {
            let run = said(start..start + length);
            let mut end = start + length;
            while end + length <= words.len() && said(end..end + length) == run {
                end += length;
            }
            if end - start >= length * REPEATED_RUNS {
                return Some(start + length..end);
            }
        }
    }
    None
}

fn without(heard: Heard, out: &HashSet<usize>) -> Heard {
    if out.is_empty() {
        return heard;
    }
    let mut kept = Heard {
        language: heard.language,
        ..Heard::default()
    };
    for segment in heard.segments {
        let (from, to) = segment.words;
        let first = kept.words.len();
        let words = (from..to).filter(|index| !out.contains(index));
        kept.words
            .extend(words.map(|index| heard.words[index].clone()));
        let end = kept.words.len();
        if end == first {
            continue;
        }
        let is_whole = end - first == to - from;
        kept.segments.push(Segment {
            text: if is_whole {
                segment.text
            } else {
                words_text(&kept.words[first..])
            },
            words: (first, end),
            ..segment
        });
    }
    kept
}

/// A short answer the model isn't sure of.
fn is_noise(words: &[Word]) -> bool {
    if words.is_empty() || words.len() > 4 {
        return false;
    }
    let sureness = words.iter().map(|word| word.sureness);
    let least = sureness.clone().fold(f64::INFINITY, f64::min);
    let most = sureness.fold(f64::NEG_INFINITY, f64::max);
    let said = plain(&words_text(words));
    let is_usual = NOISE_ANSWERS.contains(&said.as_str());
    (is_usual && least < 0.5) || (words.len() <= 2 && most < 0.3)
}

fn kept_within(mut heard: Heard, seconds: f64) -> Heard {
    for word in &mut heard.words {
        word.start = within(word.start, seconds);
        word.end = within(word.end, seconds);
    }
    for segment in &mut heard.segments {
        segment.start = within(segment.start, seconds);
        segment.end = within(segment.end, seconds);
    }
    heard
}

#[cfg(test)]
mod tests {
    use uncut_core::transcript::Quiet;

    use super::*;

    /// One word every half second, and a segment for every line.
    fn heard(lines: &[&str], sureness: f64) -> Heard {
        let mut heard = Heard::default();
        for line in lines {
            let first = heard.words.len();
            for text in line.split(' ') {
                let start = heard.words.len() as f64 / 2.0;
                heard.words.push(Word {
                    text: text.to_owned(),
                    start,
                    end: start + 0.4,
                    sureness,
                    moments: None,
                    quiet: Quiet::default(),
                });
            }
            let end = heard.words.len();
            heard.segments.push(Segment {
                start: first as f64 / 2.0,
                end: end as f64 / 2.0,
                text: (*line).to_owned(),
                words: (first, end),
            });
        }
        heard
    }

    fn said(heard: &Heard) -> String {
        words_text(&heard.words)
    }

    #[test]
    fn loops_are_said_once() {
        let (lines, doubt) = believed(
            heard(&["Hi there.", "hi there", "Hi, there!", "Bye"], 0.9),
            20.0,
        );
        assert_eq!(
            (said(&lines).as_str(), doubt),
            ("Hi there. Bye", Some(Doubt::Repeats))
        );
        let run = "so we go on and on we go on and on we go on and on we go on and on home";
        let (words, doubt) = believed(heard(&[run], 0.9), 20.0);
        assert_eq!(said(&words), "so we go on and on home");
        assert_eq!(doubt, Some(Doubt::Repeats));
        assert_eq!(words.segments[0].text, "so we go on and on home");
    }

    #[test]
    fn noise_and_too_many_words_say_nothing() {
        let (noise, doubt) = believed(heard(&["Thank you."], 0.4), 3.0);
        assert_eq!((noise.words.len(), doubt), (0, Some(Doubt::Noise)));
        let (sure, doubt) = believed(heard(&["Thank you."], 0.9), 3.0);
        assert_eq!((sure.words.len(), doubt), (2, None));
        let mut fast = heard(&["a b c d e f g h i"], 0.9);
        fast.words.iter_mut().for_each(|word| word.start /= 100.0);
        assert_eq!(believed(fast, 1.0).1, Some(Doubt::TooManyWords));
        let (inside, doubt) = believed(heard(&["one two three four"], 0.9), 1.2);
        assert_eq!(
            (said(&inside).as_str(), doubt),
            ("one two three", Some(Doubt::Outside))
        );
        assert_eq!(inside.words[2].end, 1.2);
    }
}
