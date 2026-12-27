use super::reads::ESCAPED_SPACE;

/// Whether every shell cuts the line into the words that this module sees. What only some of them
/// or some of their settings read in another way doesn't count as plain: comments, `^` and `~` in
/// names, blanks that aren't a space or a tab, control characters.
pub(super) fn is_plain_text(line: &str) -> bool {
    let mut quote = None;
    let mut before = ' ';
    for sign in line.chars() {
        let is_plain = match quote {
            Some(_) => !is_control(sign),
            None => is_plain_sign(sign, before),
        };
        if !is_plain {
            return false;
        }
        quote = match (quote, sign) {
            (Some(open), sign) if sign == open => None,
            (None, '\'' | '"') => Some(sign),
            (quote, _) => quote,
        };
        before = sign;
    }
    quote.is_none()
}

fn is_plain_sign(sign: char, before: char) -> bool {
    match sign {
        ' ' | '\t' | '\n' => true,
        '#' | '^' => false,
        '~' => matches!(before, ' ' | '\t' | '\n'),
        sign => !sign.is_whitespace() && !is_control(sign) && !is_unseen(sign),
    }
}

fn is_control(sign: char) -> bool {
    sign.is_control() && !matches!(sign, '\t' | '\n' | ESCAPED_SPACE)
}

/// They look like nothing or like a blank and are part of a word.
fn is_unseen(sign: char) -> bool {
    matches!(sign, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_shells_read_differently_are_not_plain() {
        for line in [
            "ls -l media",
            "cat 'a # b' \"c^d\"",
            "ls ~",
            "cat ż.md\ncat b",
        ] {
            assert!(is_plain_text(line), "{line:?}");
        }
        for line in [
            "ls # x",
            "#",
            "cat a#",
            "cat a^b",
            "cat a~b",
            "ls\u{a0}-l",
            "ls\r",
            "ls \u{7f}",
            "echo 'a\u{1b}b'",
            "echo 'a",
            "echo \"a",
            "ls a\u{200b}b",
        ] {
            assert!(!is_plain_text(line), "{line:?}");
        }
    }
}
