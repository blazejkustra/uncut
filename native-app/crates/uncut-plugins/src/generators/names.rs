//! What generated files and their media are called.

use std::collections::HashSet;
use std::sync::LazyLock;

use jiff::civil::DateTime;
use regex::Regex;
use uncut_compat::text::{first_units, trim, utf16_len};

const LONGEST_NAME: usize = 60;
const LONGEST_FILE_WORDS: usize = 40;
const FILE_WORDS: usize = 5;
const LONGEST_PHRASE: usize = 48;
/// A phrase is cut at a word when one ends after this.
const SHORTEST_PHRASE: usize = 20;

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is a constant")
}

static EXTENSION: LazyLock<Regex> = LazyLock::new(|| pattern(r"\.[A-Za-z0-9]{2,4}$"));
static NOT_FOR_FILES: LazyLock<Regex> = LazyLock::new(|| pattern(r"[^A-Za-z0-9 ._-]+"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+"));
static NOT_IN_WORDS: LazyLock<Regex> = LazyLock::new(|| pattern(r"[^a-z0-9]+"));
static ARTICLE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^(a|an|the)\s+"));
static END_MARKS: LazyLock<Regex> = LazyLock::new(|| pattern(r"[\s.,;:!?-]+$"));

/// The file's name without its extension: the user's, or the first words of the prompt with the
/// time. Never a path: no slashes, and no dot in front.
pub fn file_name(name: Option<&str>, prompt: &str, now: DateTime) -> String {
    if let Some(name) = name {
        let name = EXTENSION.replace(name, "");
        let name = NOT_FOR_FILES.replace_all(&name, "");
        let name = name.trim_start_matches(|letter: char| letter == '.' || letter.is_whitespace());
        let name = first_units(name.trim_end(), LONGEST_NAME);
        if name.contains(|letter: char| letter.is_ascii_alphanumeric()) {
            return name;
        }
    }
    let lower = prompt.to_lowercase();
    let words = NOT_IN_WORDS.replace_all(&lower, " ");
    let words: Vec<_> = words.split(' ').filter(|word| !word.is_empty()).collect();
    let words = words[..words.len().min(FILE_WORDS)].join("-");
    let words = first_units(&words, LONGEST_FILE_WORDS);
    let words = if words.is_empty() {
        "generated"
    } else {
        &words
    };
    format!("{words} {}", now.strftime("%Y%m%d-%H%M%S"))
}

/// The name of the media: the user's, or the prompt as a short phrase. Numbered when the project
/// has it already.
pub fn display_name(name: Option<&str>, prompt: &str, taken: &HashSet<String>) -> String {
    let given = name.map(|name| {
        let name = EXTENSION.replace(name, "");
        first_units(trim(&SPACES.replace_all(&name, " ")), LONGEST_NAME)
    });
    let given = given.filter(|name| name.contains(char::is_alphanumeric));
    let base = given.unwrap_or_else(|| phrase(prompt));
    let numbered = (2..).map(|number| format!("{base} {number}"));
    let mut names = std::iter::once(base.clone()).chain(numbered);
    let free = names.find(|name| !taken.contains(name));
    free.unwrap_or(base)
}

/// "A yellow sun over a navy sea." gives "Yellow sun over a navy sea".
fn phrase(prompt: &str) -> String {
    let line = SPACES.replace_all(prompt, " ");
    let mut phrase = ARTICLE.replace(trim(&line), "").into_owned();
    if utf16_len(&phrase) > LONGEST_PHRASE {
        phrase = first_units(&phrase, LONGEST_PHRASE);
        let is_late = |end: &usize| utf16_len(&phrase[..*end]) >= SHORTEST_PHRASE;
        if let Some(end) = phrase.rfind(' ').filter(is_late) {
            phrase.truncate(end);
        }
    }
    let phrase = END_MARKS.replace(&phrase, "");
    let mut letters = phrase.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Generated".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(name: Option<&str>, prompt: &str) -> String {
        display_name(name, prompt, &HashSet::new())
    }

    #[test]
    fn a_media_is_named_after_its_prompt() {
        assert_eq!(
            shown(None, "A yellow sun over a navy sea"),
            "Yellow sun over a navy sea"
        );
        assert_eq!(
            shown(None, "the logo drawing itself."),
            "Logo drawing itself"
        );
        assert_eq!(
            shown(None, "  whoosh   as a card slides in!  "),
            "Whoosh as a card slides in"
        );
        assert_eq!(
            shown(None, "Title card: Launch day"),
            "Title card: Launch day"
        );
        assert_eq!(
            shown(
                None,
                "A flat illustration of a phone on a desk with soft morning light and a plant"
            ),
            "Flat illustration of a phone on a desk with"
        );
        assert_eq!(shown(Some("title card.svg"), "x"), "title card");
        assert_eq!(shown(None, ""), "Generated");
        let taken = ["Yellow sun", "Yellow sun 2"].map(String::from).into();
        assert_eq!(display_name(None, "A yellow sun", &taken), "Yellow sun 3");
    }

    #[test]
    fn a_file_is_named_after_the_time_and_never_leaves_its_folder() {
        let now = jiff::civil::date(2026, 10, 14).at(7, 40, 54, 0);
        let name = |name: &str| file_name(Some(name), "A sun", now);
        assert_eq!(
            file_name(None, "A yellow sun over a navy sea", now),
            "a-yellow-sun-over-a 20261014-074054"
        );
        assert_eq!(file_name(None, "日本", now), "generated 20261014-074054");
        assert_eq!(name("title card.png"), "title card");
        assert_eq!(name("../../etc/passwd"), "etcpasswd");
        assert_eq!(name("..hidden"), "hidden");
        for nothing in ["..", ".", "///", "", " . "] {
            assert_eq!(name(nothing), "a-sun 20261014-074054", "{nothing}");
        }
    }
}
