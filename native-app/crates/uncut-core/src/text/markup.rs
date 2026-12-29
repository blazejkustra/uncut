//! The markup of a text, [[accent]], **bold** and `mono`, as far as its moves count its letters.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use uncut_compat::pattern::{Regex, compile};
use uncut_compat::text::is_white_space;

/// Stands for a mark that isn't drawn. No text holds it by the time marks are looked for.
const MARK: char = '<';
/// What a `<` of the text becomes: any other letter counts the same.
const LETTER: &str = "&";

static MARKS: LazyLock<[Regex; 3]> = LazyLock::new(|| {
    [r"\[\[([\s\S]*?)\]\]", r"\*\*([\s\S]+?)\*\*", r"`([^`]+)`"]
        .map(|pattern| compile(pattern).expect("the marks are valid patterns"))
});

const ENDS: [(&str, &str); 3] = [("[[", "]]"), ("**", "**"), ("`", "`")];

/// The text with every mark that counts replaced by `MARK`.
fn marked(text: &str) -> Cow<'_, str> {
    if !text.contains(['[', '*', '`', MARK]) {
        return Cow::Borrowed(text);
    }
    let mut marked = text.replace(MARK, LETTER);
    for mark in MARKS.iter() {
        marked = mark.replace_all(&marked, "<${1}<").into_owned();
    }
    Cow::Owned(marked)
}

/// How many characters of a text show.
pub fn character_count(text: &str) -> usize {
    let shown = marked(text);
    shown.chars().filter(|letter| *letter != MARK).count()
}

/// How many words of a text show. A mark inside a word doesn't end it.
pub fn word_count(text: &str) -> usize {
    let shown = marked(text).replace(MARK, "");
    let words = shown.split(is_white_space);
    words.filter(|word| !word.is_empty()).count()
}

/// The text as it reads, without the marks that count.
pub fn without_marks(text: &str) -> String {
    let mut plain = text.to_string();
    for mark in MARKS.iter() {
        plain = mark.replace_all(&plain, "${1}").into_owned();
    }
    plain
}

/// Other words in a marked text. A mark stays on its phrase where that is still there, else on the
/// first or the last word when it began or ended the text.
pub fn reworded(text: &str, words: &str) -> String {
    if words == without_marks(text) {
        return text.to_string();
    }
    let mut new = words.to_string();
    if without_marks(words) != words {
        return new;
    }
    for (mark, (open, close)) in MARKS.iter().zip(ENDS) {
        for run in mark.captures_iter(text) {
            let Some(whole) = run.get(0) else {
                continue;
            };
            let (before, after) = (&text[..whole.start()], &text[whole.end()..]);
            let is_edge = (before.trim().is_empty(), after.trim().is_empty());
            if let Some(place) = place_in(&new, &without_marks(&run[1]), is_edge) {
                let phrase = format!("{open}{}{close}", &new[place.clone()]);
                new.replace_range(place, &phrase);
            }
        }
    }
    new
}

fn place_in(words: &str, phrase: &str, is_edge: (bool, bool)) -> Option<Range<usize>> {
    if let Some(start) = words.find(phrase).filter(|_| !phrase.is_empty()) {
        return Some(start..start + phrase.len());
    }
    let inner = words.trim();
    let (first, last) = (
        inner.split(is_white_space).next()?,
        inner.rsplit(is_white_space).next()?,
    );
    let start = words.len() - words.trim_start().len();
    let end = words.trim_end().len();
    let place = match is_edge {
        (true, true) => start..end,
        (true, false) => start..start + first.len(),
        (false, true) => end - last.len()..end,
        (false, false) => return None,
    };
    (!place.is_empty()).then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_words_keep_the_mark_where_it_was() {
        let text = "Golden [[hour]] at the bay";
        assert_eq!(without_marks(text), "Golden hour at the bay");
        assert_eq!(reworded(text, "Golden hour at the bay"), text);
        assert_eq!(reworded(text, "One hour to go"), "One [[hour]] to go");
        assert_eq!(reworded(text, "Blue sea"), "Blue sea");
        assert_eq!(reworded(text, "[[Blue]] sea"), "[[Blue]] sea");
        assert_eq!(
            reworded("Make it [[stand out]]", "Let it shine"),
            "Let it [[shine]]"
        );
        assert_eq!(reworded("[[Big]] news", "Small talk"), "[[Small]] talk");
        assert_eq!(reworded("[[All of it]]", "Another one"), "[[Another one]]");
        assert_eq!(reworded("Make it [[stand out]]", ""), "");
    }

    #[test]
    fn marks_are_not_counted() {
        assert_eq!(character_count("a [[b]] **c** `d`"), 7);
        assert_eq!(word_count("a [[b]] **c** `d`"), 4);
    }

    #[test]
    fn a_mark_inside_a_word_keeps_it_one_word() {
        assert_eq!(word_count("un[[cut]] now"), 2);
        assert_eq!(character_count("un[[cut]] now"), 9);
    }

    #[test]
    fn marks_without_an_end_are_letters() {
        assert_eq!(character_count("[[a **b"), 7);
        assert_eq!(character_count("a < b & c"), 9);
    }
}
