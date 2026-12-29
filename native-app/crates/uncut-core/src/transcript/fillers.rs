use std::collections::HashSet;
use std::sync::LazyLock;

use uncut_compat::pattern::{self, Regex};
use uncut_compat::text::trim;
use uncut_model::CaptionWord;

use super::speech::Transcript;

/// Sounds without a meaning, by language. They are safe to cut.
pub const HESITATIONS: [(&str, &[&str]); 2] = [
    (
        "en",
        &[
            "um", "umm", "uh", "uhh", "uhm", "er", "erm", "hmm", "mm", "mmm",
        ],
    ),
    (
        "pl",
        &[
            "yyy", "yy", "yyyy", "eee", "ee", "eeee", "eem", "yyym", "hmm", "mmm", "mhm",
        ],
    ),
];

/// They may also be a word, so they only count between two silences.
const ALONE: [&str; 3] = ["ah", "ahh", "aah"];

/// Words that often fill a pause and often mean something, the longest first.
pub const DISCOURSE: [(&str, &[&str]); 2] = [
    ("en", &["you know", "i mean"]),
    ("pl", &["tak jakby", "no", "znaczy", "jakby", "wiesz"]),
];

static PUNCTUATION: LazyLock<Regex> =
    LazyLock::new(|| pattern::compile(r"[^\p{L}\p{N}' ]+").expect("a fixed pattern compiles"));

const CLAUSE_ENDS: [char; 5] = [',', '.', '?', '!', '…'];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillerKind {
    Hesitation,
    /// It may mean something: a person or the agent decides.
    Maybe,
}

/// Words that fill a pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filler {
    pub index: usize,
    pub words: usize,
    pub kind: FillerKind,
}

/// The fillers among words. None are known in other languages than English and Polish.
pub fn fillers_of(transcript: &Transcript) -> Vec<Filler> {
    let (words, language) = (&transcript.words, transcript.language.as_deref());
    let (Some(hesitations), Some(discourse)) = (
        list_of(&HESITATIONS, language),
        list_of(&DISCOURSE, language),
    ) else {
        return Vec::new();
    };
    let bare: Vec<_> = words.iter().map(|word| bare(&word.text)).collect();
    let quiets = transcript.quiets.as_deref().unwrap_or_default();
    let stands_alone = |index: usize| {
        let quiet = quiets.get(index);
        quiet.is_some_and(|quiet| quiet.before && quiet.after)
    };
    let mut fillers = Vec::new();
    let mut index = 0;
    while index < words.len() {
        let mut taken = 1;
        let word = bare[index].as_str();
        if hesitations.contains(&word) || ALONE.contains(&word) && stands_alone(index) {
            fillers.push(Filler {
                index,
                words: 1,
                kind: FillerKind::Hesitation,
            });
        } else if let Some(count) = phrase_at(&bare[index..], discourse)
            && stands_apart(words, index, count)
        {
            taken = count;
            fillers.push(Filler {
                index,
                words: count,
                kind: FillerKind::Maybe,
            });
        }
        index += taken;
    }
    fillers
}

/// The text of a word whose sentence began with a filler that is gone, now with a capital. `gone` has
/// the text of a filler that isn't there any more, by its place in the transcript.
pub fn begins_after_fillers<'a>(
    text: &str,
    index: usize,
    gone: impl Fn(usize) -> Option<&'a str>,
) -> Option<String> {
    let has_capital = |text: &str| text.trim_start().starts_with(char::is_uppercase);
    if !(0..index).rev().map_while(gone).any(has_capital) {
        return None;
    }
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    Some(first.chain(letters).collect())
}

/// The places of the words that are hesitations.
pub(crate) fn hesitations_in(transcript: &Transcript) -> HashSet<usize> {
    let fillers = fillers_of(transcript);
    let hesitations = fillers
        .iter()
        .filter(|filler| filler.kind == FillerKind::Hesitation);
    hesitations
        .flat_map(|filler| filler.index..filler.index + filler.words)
        .collect()
}

pub(super) fn knows_fillers(language: Option<&str>) -> bool {
    list_of(&HESITATIONS, language).is_some()
}

fn list_of(
    lists: &[(&str, &'static [&'static str])],
    language: Option<&str>,
) -> Option<&'static [&'static str]> {
    let mut lists = lists.iter();
    let (_, list) = lists.find(|(known, _)| Some(*known) == language)?;
    Some(list)
}

/// How many words the phrase has that starts here.
fn phrase_at(bare: &[String], phrases: &[&str]) -> Option<usize> {
    let starts = |phrase: &&&str| {
        let parts: Vec<_> = phrase.split(' ').collect();
        bare.len() >= parts.len() && bare.iter().zip(parts).all(|(word, part)| word == part)
    };
    let phrase = phrases.iter().find(starts)?;
    Some(phrase.split(' ').count())
}

/// A single word fills a pause only next to a comma or the end of a sentence.
fn stands_apart(words: &[CaptionWord], index: usize, count: usize) -> bool {
    let ends_clause = |word: &CaptionWord| word.text.ends_with(CLAUSE_ENDS);
    let follows_an_end = index
        .checked_sub(1)
        .is_none_or(|before| ends_clause(&words[before]));
    count > 1 || ends_clause(&words[index + count - 1]) || follows_an_end
}

/// A word without its case and punctuation.
fn bare(text: &str) -> String {
    let letters = PUNCTUATION
        .replace_all(&text.to_lowercase(), "")
        .into_owned();
    trim(&letters).to_owned()
}
