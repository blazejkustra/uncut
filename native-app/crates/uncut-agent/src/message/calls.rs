//! `/name` in a message: a skill the user calls.

use std::ops::Range;

use uncut_compat::text::is_white_space;

use crate::js::patterns;

patterns! {
    SKILL_ID = r"^[a-z0-9]+(?:-[a-z0-9]+)*$";
    CLAUDE_SKILL_ID = r"^[A-Za-z0-9][A-Za-z0-9._:-]*$";
    COMMAND = r"^[\s\u200b-\u200d\u2060\ufeff]*\/";
}

/// A name after a "/" that stands at the start, after a space or after a "(", and is no path.
struct Called<'a> {
    /// With the "/".
    place: Range<usize>,
    name: &'a str,
}

fn slash_words<'a>(text: &'a str, is_colon_allowed: bool) -> impl Iterator<Item = Called<'a>> {
    text.match_indices('/').filter_map(move |(at, _)| {
        let before = text[..at].chars().next_back();
        if before.is_some_and(|before| before != '(' && !is_white_space(before)) {
            return None;
        }
        let rest = &text[at + 1..];
        let is_part = |character: char| {
            character.is_ascii_alphanumeric()
                || matches!(character, '_' | '/' | '.' | '-')
                || (is_colon_allowed && character == ':')
        };
        let end = rest
            .find(|character| !is_part(character))
            .unwrap_or(rest.len());
        let name = rest[..end].trim_end_matches(['.', '-', ':']);
        let place = at..at + 1 + name.len();
        Some(Called { place, name })
    })
}

/// The installed skills a message calls, in order, each once.
pub fn skills(text: &str, installed: &[String]) -> Vec<String> {
    let mut called: Vec<String> = Vec::new();
    for word in slash_words(text, false).filter(|word| SKILL_ID.is_match(word.name)) {
        let is_known = installed.iter().any(|id| id == word.name);
        if is_known && !called.iter().any(|id| id == word.name) {
            called.push(word.name.to_string());
        }
    }
    called
}

/// The names that may be skills of the user's own Claude Code, in order.
pub fn claude_skills(text: &str) -> Vec<&str> {
    let words = slash_words(text, true).map(|word| word.name);
    words
        .filter(|name| CLAUDE_SKILL_ID.is_match(name))
        .collect()
}

/// The user's words as the agent gets them. Called skills become words, and what starts with
/// another "/" is never read as a command of Claude Code itself.
pub fn as_words(text: &str, called: &[String]) -> String {
    let mut words = String::new();
    let mut from = 0;
    for word in slash_words(text, false).filter(|word| called.iter().any(|id| id == word.name)) {
        words += &text[from..word.place.start];
        words += &format!("(skill {})", word.name);
        from = word.place.end;
    }
    words += &text[from..];
    if COMMAND.is_match(&words) {
        let start = words.trim_start_matches(is_white_space);
        return format!("The user wrote: {start}");
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_calls_no_skill() {
        let installed = ["tmp".to_string(), "launch-promo".to_string()];
        assert_eq!(skills("/tmp/x and a/tmp", &installed), Vec::<String>::new());
        assert_eq!(
            skills("use (/launch-promo). /tmp.", &installed),
            ["launch-promo", "tmp"]
        );
    }

    #[test]
    fn a_message_never_starts_as_a_command() {
        let called = ["launch-promo".to_string()];
        assert_eq!(
            as_words("/launch-promo now", &called),
            "(skill launch-promo) now"
        );
        assert_eq!(as_words(" /clear", &called), "The user wrote: /clear");
    }
}
