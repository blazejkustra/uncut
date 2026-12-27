//! Names a transcript gets nearly right. whisper hears "Claude Code" as "Cloud Code"; the brief of
//! the project says what the video is about, and words that sound like one of its names are written
//! as that name.

use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::pattern::{self, Regex};
use uncut_compat::text::is_white_space;

use super::speech::{Word, words_text};

static NAME: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"\b(?:[A-Z][\w-]*[A-Za-z0-9])(?:\s+[A-Z][\w-]*[A-Za-z0-9]){1,2}\b";
    pattern::compile(name).expect("a fixed pattern compiles")
});
static SENTENCE_START: LazyLock<Regex> = LazyLock::new(|| {
    pattern::compile(r#"(?:^|[.!?:;]\s+|"\s*)$"#).expect("a fixed pattern compiles")
});
static NOT_LETTERS: LazyLock<Regex> =
    LazyLock::new(|| pattern::compile(r"[^\p{L}\p{N}]").expect("a fixed pattern compiles"));

/// From this many letters on, a name may be heard with two wrong ones.
const LONG_NAME: usize = 8;

/// Two or three words in a row with a capital letter. The first word of a sentence doesn't count.
pub(super) fn names_in(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for found in NAME.find_iter(text) {
        let mut name = found.as_str().to_owned();
        if SENTENCE_START.is_match(&text[..found.start()]) {
            name = parts_of(&name)[1..].join(" ");
        }
        if name.contains(' ') && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn parts_of(name: &str) -> Vec<&str> {
    let parts = name.split(is_white_space);
    parts.filter(|part| !part.is_empty()).collect()
}

/// The names in the project's `brief.json`.
pub(crate) fn names_of_brief(project_folder: &Path) -> Vec<String> {
    let brief = fs::read_to_string(project_folder.join("brief.json"));
    let brief = brief.ok().and_then(|brief| json::parse(&brief).ok());
    let brief = brief.unwrap_or_default();
    let mut texts = Vec::new();
    collect_texts(&brief, &mut texts);
    let mut names: Vec<String> = Vec::new();
    for name in texts.into_iter().flat_map(names_in) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn collect_texts<'a>(value: &'a Value, texts: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => texts.push(text),
        Value::Array(list) => list.iter().for_each(|value| collect_texts(value, texts)),
        Value::Object(object) => object
            .values()
            .for_each(|value| collect_texts(value, texts)),
        _ => {}
    }
}

fn letters(text: &str) -> Vec<u16> {
    let lower = text.to_lowercase();
    NOT_LETTERS.replace_all(&lower, "").encode_utf16().collect()
}

/// How many letters have to change to get from one to the other.
fn distance(a: &[u16], b: &[u16]) -> usize {
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for (row_index, letter) in a.iter().enumerate() {
        let mut row = vec![row_index + 1];
        for (index, other) in b.iter().enumerate() {
            let changed = last[index] + usize::from(letter != other);
            row.push(changed.min(last[index + 1] + 1).min(row[index] + 1));
        }
        last = row;
    }
    last[b.len()]
}

fn sounds_like(heard: &str, name: &str) -> bool {
    let (heard, name) = (letters(heard), letters(name));
    let most = if name.len() >= LONG_NAME { 2 } else { 1 };
    !heard.is_empty() && heard.first() == name.first() && distance(&heard, &name) <= most
}

/// The marks before and after the letters of a text.
fn marks_around(text: &str) -> (&str, &str) {
    let is_mark = |character: char| NOT_LETTERS.is_match(character.encode_utf8(&mut [0; 4]));
    let rest = text.trim_start_matches(is_mark);
    let lead = &text[..text.len() - rest.len()];
    let bare = text.trim_end_matches(is_mark);
    (lead, &text[bare.len()..])
}

/// A name that replaced what was heard.
pub(super) struct Correction {
    heard: String,
    name: String,
}

/// Writes the names over the words that sound like them. Marks around them stay.
pub(super) fn correct_words(words: &mut [Word], names: &[String]) -> Vec<Correction> {
    let mut corrections = Vec::new();
    for name in names {
        let parts = parts_of(name);
        for start in 0..(words.len() + 1).saturating_sub(parts.len()) {
            let run = &mut words[start..start + parts.len()];
            let heard = words_text(run);
            let (lead, tail) = marks_around(&heard);
            let bare_end = heard.len().saturating_sub(tail.len()).max(lead.len());
            let bare = &heard[lead.len()..bare_end];
            if bare == name || !sounds_like(&heard, name) {
                continue;
            }
            corrections.push(Correction {
                heard: bare.to_owned(),
                name: name.clone(),
            });
            write_name(run, &parts);
        }
    }
    corrections
}

fn write_name(run: &mut [Word], parts: &[&str]) {
    let last = run.len() - 1;
    for (index, (word, part)) in run.iter_mut().zip(parts).enumerate() {
        let (lead, tail) = marks_around(&word.text);
        let lead = if index == 0 { lead } else { "" };
        let tail = if index == last { tail } else { "" };
        word.text = format!("{lead}{part}{tail}");
    }
}

pub(super) fn correct_text(text: &mut String, corrections: &[Correction]) {
    for correction in corrections {
        if text.contains(&correction.heard) {
            *text = text.replace(&correction.heard, &correction.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use uncut_core::transcript::Quiet;

    use super::*;

    fn words(text: &str) -> Vec<Word> {
        text.split(' ')
            .map(|text| Word {
                text: text.to_owned(),
                start: 0.0,
                end: 0.0,
                sureness: 1.0,
                moments: None,
                quiet: Quiet::default(),
            })
            .collect()
    }

    #[test]
    fn a_name_that_is_a_letter_off_is_corrected_with_its_marks() {
        let names = names_in("We show Claude Code. Then GitHub Actions run, with DM Sans on top.");
        assert_eq!(names, ["Claude Code", "GitHub Actions", "DM Sans"]);
        let mut said = words("open \u{201c}Cloud Code,\u{201d} then Claude Code and Cold Coat");
        let corrections = correct_words(&mut said, &names);
        assert_eq!(
            words_text(&said),
            "open \u{201c}Claude Code,\u{201d} then Claude Code and Cold Coat"
        );
        let mut text = "Cloud Code is open".to_owned();
        correct_text(&mut text, &corrections);
        assert_eq!(text, "Claude Code is open");
    }

    #[test]
    fn a_sentence_doesnt_begin_with_a_name() {
        assert_eq!(names_in("The Codex app"), Vec::<String>::new());
        assert_eq!(names_in("Our Codex App and Store"), ["Codex App"]);
    }
}
