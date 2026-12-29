//! The words of messages, and what the rules look for in texts.

use std::sync::LazyLock;

use uncut_compat::number::{round, to_fixed, to_text};
use uncut_compat::pattern::{Regex, compile, compile_ignoring_case};
use uncut_compat::text::{is_white_space, trim};
use uncut_model::Frame;

const LABEL_LENGTH: usize = 32;
const DOTS: [char; 4] = ['·', '•', '∙', '⋅'];
const LINE_ENDS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];
const BLANKS: [char; 2] = [' ', '\t'];
/// Words of code around a star: "import * from".
const CODE_WORDS: [&str; 9] = [
    "import", "export", "select", "from", "count", "return", "where", "and", "or",
];

/// Phrases that could sit under any product.
pub(crate) const FILLER_PHRASES: [&str; 21] = [
    "seamlessly",
    "seamless",
    "effortlessly",
    "effortless",
    "unlock",
    "unlocks",
    "unleash",
    "the future of",
    "game-changer",
    "game changer",
    "revolutionize",
    "revolutionary",
    "supercharge",
    "next-level",
    "next level",
    "cutting-edge",
    "like never before",
    "elevate your",
    "empower",
    "whatever the",
    "in today's world",
];

static FILLERS: LazyLock<Phrases> = LazyLock::new(|| Phrases::new(&FILLER_PHRASES));

static MARKS: LazyLock<[Regex; 3]> =
    LazyLock::new(|| [r"\[\[([\s\S]*?)\]\]", r"\*\*([\s\S]+?)\*\*", r"`([^`]+)`"].map(built_in));
static CODE_SPAN: LazyLock<Regex> = LazyLock::new(|| built_in(r"`[^`\n]*`"));
static LAST_WORD: LazyLock<Regex> = LazyLock::new(|| built_in(r"([\p{L}\p{N}_]+)[^\p{L}\p{N}_]*$"));
static ABBREVIATION: LazyLock<Regex> = LazyLock::new(|| {
    compile_ignoring_case(r"(?:^|[^\p{L}])(etc|e\.g|i\.e|vs|inc|ltd|co|jr|sr|approx|corp)$")
        .expect("the app's own pattern is valid")
});

/// A pattern of the app itself.
pub(crate) fn built_in(pattern: &str) -> Regex {
    compile(pattern).expect("the app's own patterns are valid")
}

/// "1.5 s".
pub(crate) fn seconds(frames: Frame, fps: f64) -> String {
    format!("{} s", to_fixed(round(frames / fps * 10.0) / 10.0, 1))
}

/// "−3.5 dB", with a real minus sign.
pub(crate) fn decibels(db: f64) -> String {
    let sign = if db > 0.0 {
        "+"
    } else if db < 0.0 {
        "−"
    } else {
        ""
    };
    format!("{sign}{} dB", to_text((round(db * 10.0) / 10.0).abs()))
}

/// "one, two and three".
pub(crate) fn last_with_and(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [others @ .., last] => format!("{} and {last}", others.join(", ")),
    }
}

/// The text without its marks. What they enclose stays.
pub(crate) fn unmarked(text: Option<&str>) -> String {
    let text = text.unwrap_or_default();
    if !text.contains(['[', '*', '`']) {
        return text.to_owned();
    }
    let unmark = |text: String, mark: &Regex| mark.replace_all(&text, "${1}").into_owned();
    MARKS.iter().fold(text.to_owned(), unmark)
}

/// A text's words for messages: on one line and cut short.
pub(crate) fn label(text: Option<&str>) -> String {
    let plain = unmarked(text);
    let words = plain.split(is_white_space).filter(|word| !word.is_empty());
    let line = words.collect::<Vec<_>>().join(" ");
    if line.len() <= LABEL_LENGTH {
        return line;
    }
    let units: Vec<u16> = line.encode_utf16().collect();
    if units.len() <= LABEL_LENGTH {
        return line;
    }
    let short = String::from_utf16_lossy(&units[..LABEL_LENGTH - 1]);
    format!("{}…", short.trim_end_matches(is_white_space))
}

/// The start of a text, as `text.slice(0, length)`. Half a surrogate pair becomes U+FFFD.
pub(crate) fn first_units(text: &str, length: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(length).collect();
    String::from_utf16_lossy(&units)
}

/// Phrases to look for as whole words in any case, with any white space between their words.
pub(crate) struct Phrases(Regex);

impl Phrases {
    pub fn new<T: AsRef<str>>(phrases: &[T]) -> Self {
        let alternatives: Vec<_> = phrases
            .iter()
            .map(|phrase| escaped(trim(phrase.as_ref())))
            .collect();
        let pattern = format!(
            r"(?:^|[^\p{{L}}\p{{N}}])({})(?:[^\p{{L}}\p{{N}}]|$)",
            alternatives.join("|")
        );
        Self(compile_ignoring_case(&pattern).expect("an escaped phrase is a valid pattern"))
    }

    /// Every phrase in the text, in its order. Phrases have to end with a letter or a number.
    fn all_in<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a str> {
        let mut from = 0;
        std::iter::from_fn(move || {
            let found = self.0.captures_at(text, from)?.get(1)?;
            from = found.end();
            Some(found.as_str())
        })
    }

    pub fn first_in<'a>(&self, text: &'a str) -> Option<&'a str> {
        Some(self.0.captures(text)?.get(1)?.as_str())
    }
}

fn escaped(phrase: &str) -> String {
    let words = phrase.split(is_white_space).filter(|word| !word.is_empty());
    let escape = |word: &str| {
        let mut escaped = String::with_capacity(word.len());
        for character in word.chars() {
            if r".*+?^${}()|[]\".contains(character) {
                escaped.push('\\');
            }
            escaped.push(character);
        }
        escaped
    };
    words.map(escape).collect::<Vec<_>>().join(r"\s+")
}

/// White space between words as one space.
pub(crate) fn single_spaced(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len());
    let mut in_space = false;
    for character in text.chars() {
        let is_space = is_white_space(character);
        if !is_space {
            spaced.push(character);
        } else if !in_space {
            spaced.push(' ');
        }
        in_space = is_space;
    }
    spaced
}

/// The filler phrases of a text, each once, in lower case.
pub(crate) fn fillers_in(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for phrase in FILLERS.all_in(text) {
        let phrase = single_spaced(&phrase.to_lowercase());
        if !found.contains(&phrase) {
            found.push(phrase);
        }
    }
    found
}

/// The text without the period at the end of its lines. None when it has none. An ellipsis and the
/// period of an abbreviation stay.
pub(crate) fn without_periods(text: &str) -> Option<String> {
    if !text.contains('.') {
        return None;
    }
    let mut fixed = String::with_capacity(text.len());
    let mut start = 0;
    for line in text.split_inclusive(LINE_ENDS) {
        let content = line.trim_end_matches(LINE_ENDS);
        match final_period(content) {
            Some((period, closing)) if !ends_with_abbreviation(&text[..start + period]) => {
                fixed.push_str(&content[..period]);
                fixed.push_str(closing);
            }
            _ => fixed.push_str(content),
        }
        fixed.push_str(&line[content.len()..]);
        start += line.len();
    }
    (fixed != text).then_some(fixed)
}

/// Where a line's last period is, and the marks that close after it.
fn final_period(line: &str) -> Option<(usize, &str)> {
    let shown = line.trim_end_matches(BLANKS);
    let mut before = shown;
    while let Some(rest) = ["]]", "**", "`"]
        .iter()
        .find_map(|mark| before.strip_suffix(mark))
    {
        before = rest;
    }
    let sentence = before.strip_suffix('.')?;
    (!sentence.ends_with('.')).then(|| (sentence.len(), &shown[before.len()..]))
}

fn ends_with_abbreviation(text: &str) -> bool {
    let line = text.rsplit('\n').next().unwrap_or_default();
    ABBREVIATION.is_match(line)
}

/// The text with commas for the dots between its words and without its bullets. None when it has
/// neither. `is_code`: a star is one of code or maths. Code spans stay as they are.
pub(crate) fn without_dots(text: &str, is_code: bool) -> Option<String> {
    if !text.contains(DOTS) && (is_code || !text.contains('*')) {
        return None;
    }
    let mut fixed = String::with_capacity(text.len());
    let mut starts_line = true;
    let mut end = 0;
    for span in CODE_SPAN.find_iter(text) {
        fixed.push_str(&without_dots_in(
            &text[end..span.start()],
            starts_line,
            is_code,
        ));
        fixed.push_str(span.as_str());
        starts_line = false;
        end = span.end();
    }
    fixed.push_str(&without_dots_in(&text[end..], starts_line, is_code));
    (fixed != text).then_some(fixed)
}

/// A part between code spans.
fn without_dots_in(part: &str, starts_line: bool, is_code: bool) -> String {
    let commas = with_commas(&without_bullets(part, starts_line));
    if is_code {
        commas
    } else {
        without_stars(&commas)
    }
}

fn without_bullets(text: &str, starts_line: bool) -> String {
    let mut fixed = String::with_capacity(text.len());
    for (index, line) in text.split_inclusive(LINE_ENDS).enumerate() {
        let content = line.trim_start_matches(BLANKS);
        match content.strip_prefix(DOTS) {
            Some(point) if index > 0 || starts_line => {
                fixed.push_str(&line[..line.len() - content.len()]);
                fixed.push_str(point.trim_start_matches(BLANKS));
            }
            _ => fixed.push_str(line),
        }
    }
    fixed
}

fn with_commas(text: &str) -> String {
    let mut fixed = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        fixed.push(character);
        rest = &rest[character.len_utf8()..];
        if is_white_space(character) {
            continue;
        }
        let after_dot = rest.trim_start_matches(BLANKS).strip_prefix(DOTS);
        let next = after_dot.map(|after| after.trim_start_matches(BLANKS));
        if let Some(next) = next.filter(|next| starts_with_letter(next)) {
            fixed.push_str(", ");
            rest = next;
        }
    }
    fixed
}

/// Anything but white space.
fn starts_with_letter(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|next| !is_white_space(next))
}

fn without_stars(text: &str) -> String {
    let mut fixed = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let word_end = rest.find(is_white_space).unwrap_or(rest.len());
        let (word, after) = rest.split_at(word_end);
        fixed.push_str(word);
        match after_star(after) {
            Some(next) if !word.is_empty() && !is_code_star(word, next) => {
                fixed.push_str(", ");
                rest = next;
            }
            Some(next) if !word.is_empty() => {
                fixed.push_str(&after[..after.len() - next.len()]);
                rest = next;
            }
            _ => {
                let space = after.len() - after.trim_start_matches(is_white_space).len();
                fixed.push_str(&after[..space]);
                rest = &after[space..];
            }
        }
    }
    fixed
}

/// What follows a lone star with blanks around it.
fn after_star(text: &str) -> Option<&str> {
    let star = text.trim_start_matches(BLANKS);
    let after = star.strip_prefix('*').filter(|_| star.len() < text.len())?;
    let next = after.trim_start_matches(BLANKS);
    (next.len() < after.len() && starts_with_letter(next)).then_some(next)
}

fn is_code_star(before: &str, after: &str) -> bool {
    let is_digit = |character: char| character.is_ascii_digit();
    if before.ends_with(is_digit) && after.starts_with(is_digit) {
        return true;
    }
    let word = LAST_WORD.captures(before).and_then(|found| found.get(1));
    let word = word.map_or(before, |word| word.as_str());
    let is_capitals = word.len() > 1 && word.bytes().all(|byte| byte.is_ascii_uppercase());
    is_capitals
        || CODE_WORDS
            .iter()
            .any(|code| word.eq_ignore_ascii_case(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_one_short_line() {
        assert_eq!(
            label(Some(" [[Fix]]  the\n**login** `bug` ")),
            "Fix the login bug"
        );
        let long = "a".repeat(40);
        assert_eq!(label(Some(&long)), format!("{}…", "a".repeat(31)));
    }

    #[test]
    fn only_the_last_period_of_a_line_goes() {
        let fixed = without_periods("One. Two.\n[[Three.]] \nWait...");
        assert_eq!(fixed.as_deref(), Some("One. Two\n[[Three]]\nWait..."));
        assert_eq!(without_periods("Expo, RN, etc."), None);
    }

    #[test]
    fn dots_become_commas_and_bullets_go() {
        let fixed = |text| without_dots(text, false);
        assert_eq!(
            fixed("Swift · Kotlin•C").as_deref(),
            Some("Swift, Kotlin, C")
        );
        assert_eq!(fixed("• one\n• two").as_deref(), Some("one\ntwo"));
        assert_eq!(fixed("one * two").as_deref(), Some("one, two"));
        assert_eq!(fixed("`a · b` **c**"), None);
    }

    #[test]
    fn a_star_of_code_stays() {
        for text in ["2 * 3", "import * from", "COUNT * x"] {
            assert_eq!(without_dots(text, false), None, "{text}");
        }
        assert_eq!(without_dots("one * two", true), None);
    }

    #[test]
    fn fillers_are_whole_words() {
        let found = fillers_in("Unlock it, UNLOCK the  Future\nof apps. Seamlessness, unlocked");
        assert_eq!(found, ["unlock", "the future of"]);
    }
}
