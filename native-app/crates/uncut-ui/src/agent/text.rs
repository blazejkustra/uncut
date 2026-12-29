//! The agent's words made ready for the chat.

/// Up to the last space, so that a word that is still coming doesn't change under the eye.
pub fn whole_words(text: &str) -> &str {
    let end = text.rfind(char::is_whitespace);
    end.map_or("", |end| &text[..end])
}

/// Markdown in which every time inside the film links to its second, as `#17`.
pub fn linked(text: &str, end: f64) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let (mut in_code, mut in_link) = (false, false);
    let mut last = ' ';
    while let Some(next) = rest.chars().next() {
        if !in_code
            && !in_link
            && !last.is_alphanumeric()
            && last != ':'
            && let Some((length, seconds)) = time_at(rest)
            && seconds <= end
        {
            let time = &rest[..length];
            out.push_str(&format!("[{time}](#{seconds})"));
            rest = &rest[length..];
            last = '0';
            continue;
        }
        match next {
            '`' => in_code = !in_code,
            '[' => in_link = true,
            ')' | '\n' => in_link = false,
            _ => {}
        }
        out.push(next);
        last = next;
        rest = &rest[next.len_utf8()..];
    }
    out
}

/// The length and the seconds of a time such as 0:17 at the start of the text.
fn time_at(text: &str) -> Option<(usize, f64)> {
    let (minutes, after) = text.split_once(':')?;
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
    let seconds = after.get(..2)?;
    if minutes.len() > 2 || !is_number(minutes) || !is_number(seconds) {
        return None;
    }
    let follows = after[2..].chars().next();
    if follows.is_some_and(|it| it.is_alphanumeric() || it == ':') {
        return None;
    }
    let (minutes, wanted): (f64, f64) = (minutes.parse().ok()?, seconds.parse().ok()?);
    let length = text.find(':')? + 3;
    (wanted < 60.0).then_some((length, minutes * 60.0 + wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_inside_the_film_become_links() {
        let text = linked("It cuts at 0:17, then 0:20.", 21.0);
        assert_eq!(text, "It cuts at [0:17](#17), then [0:20](#20).");
    }

    #[test]
    fn shapes_code_and_later_times_stay_text() {
        for text in [
            "A 9:16 film",
            "`at 0:05`",
            "[0:05](https://example.com)",
            "00:00:05:12",
            "10:0:05",
            "1:75",
        ] {
            assert_eq!(linked(text, 21.0), text);
        }
    }

    #[test]
    fn a_longer_text_extends_the_shorter_one() {
        let text = "It opens at 0:03 on the `road` and holds until 0:12, no longer.";
        let whole = linked(text, 60.0);
        for (end, _) in text.char_indices() {
            let part = whole_words(&text[..end]);
            assert!(whole.starts_with(&linked(part, 60.0)), "{part}");
        }
    }

    #[test]
    fn a_word_shows_when_it_is_complete() {
        assert_eq!(whole_words("Six shots, gol"), "Six shots,");
        assert_eq!(whole_words("Six"), "");
    }
}
