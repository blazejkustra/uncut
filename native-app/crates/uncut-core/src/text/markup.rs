//! The markup of a text, [[accent]], **bold** and `mono`, as far as its moves count its letters.

use std::borrow::Cow;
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

#[cfg(test)]
mod tests {
    use super::*;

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
