//! The accent of some words of a text, which the text keeps as [[words]].

use std::ops::Range;

use gpui::{App, Entity, Window};
use gpui_kit::component::input::TextareaState;

use crate::assets::Icon;
use crate::parts::Button;
use crate::theme;

const MARKS: (&str, &str) = ("[[", "]]");

/// Takes the accent off the words in the range, or puts it on. Nothing selected means the word
/// at the caret. Gives the new text and what is selected in it.
fn toggled(text: &str, at: Range<usize>) -> (String, Range<usize>) {
    let (before, inner, after) = (&text[..at.start], &text[at.clone()], &text[at.end..]);
    let mark = MARKS.0.len();
    if let Some((before, after)) = before
        .strip_suffix(MARKS.0)
        .zip(after.strip_prefix(MARKS.1))
    {
        let selected = at.start - mark..at.end - mark;
        return (format!("{before}{inner}{after}"), selected);
    }
    let marked = inner.strip_prefix(MARKS.0);
    if let Some(words) = marked.and_then(|inner| inner.strip_suffix(MARKS.1)) {
        return (
            format!("{before}{words}{after}"),
            at.start..at.start + words.len(),
        );
    }
    if at.is_empty() {
        let start = before.rfind(char::is_whitespace);
        let start = start.map_or(0, |space| {
            space + before[space..].chars().next().map_or(0, char::len_utf8)
        });
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        let word = start..at.end + end;
        return match word.is_empty() {
            true => (text.to_string(), at),
            false => toggled(text, word),
        };
    }
    (
        format!("{before}{}{inner}{}{after}", MARKS.0, MARKS.1),
        at.start + mark..at.end + mark,
    )
}

fn toggle(input: &Entity<TextareaState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| {
        let text = input.value().to_string();
        let (next, selected) = toggled(&text, input.selected_range());
        if next != text {
            input.set_selected_range(0..text.len(), cx);
            input.replace(next, window, cx);
            input.set_selected_range(selected, cx);
        }
    });
}

/// The field keeps the keyboard. `then` keeps what was changed.
pub fn accent_button(
    input: &Entity<TextareaState>,
    then: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let input = input.clone();
    Button::quiet("accent-words", "Accent")
        .named("Accent the selected words")
        .with_icon(Icon::Accent)
        .size(theme::SMALL)
        .height(theme::DENSE)
        .colour(theme::TEXT_2)
        .on_press(move |_, window, cx| {
            toggle(&input, window, cx);
            then(window, cx);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_goes_on_the_words_and_off_again() {
        let (on, selected) = toggled("Fly the cliffs", 4..14);
        assert_eq!(on, "Fly [[the cliffs]]");
        assert_eq!(&on[selected.clone()], "the cliffs");
        assert_eq!(toggled(&on, selected), ("Fly the cliffs".into(), 4..14));
        assert_eq!(toggled(&on, 4..18).0, "Fly the cliffs");
    }

    #[test]
    fn nothing_selected_means_the_word_at_the_caret() {
        assert_eq!(toggled("Über łąka now", 8..8).0, "Über [[łąka]] now");
        assert_eq!(toggled("Fly [[high]] now", 7..7).0, "Fly high now");
        assert_eq!(toggled("a  b", 2..2).0, "a  b");
    }
}
