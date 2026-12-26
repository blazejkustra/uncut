use std::cmp::Ordering;

/// `text.length`.
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The order of `a < b` and of `sort()` without a function: by UTF-16 units.
pub fn compare(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `text.trim()`. Unlike `str::trim`, U+FEFF is white space here and U+0085 isn't.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_white_space)
}

pub fn is_white_space(character: char) -> bool {
    match character {
        '\u{feff}' => true,
        '\u{85}' => false,
        other => other.is_whitespace(),
    }
}
