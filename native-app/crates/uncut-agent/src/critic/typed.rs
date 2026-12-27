//! A film that shows the user's own prompt being typed types the user's words. What it types is read
//! from the scripts of its graphics.

use std::collections::{BTreeSet, HashMap};

use super::Measured;
use super::intent::{clauses, is_negated};
use crate::js::{cut, patterns, patterns_in_any_case};

/// How many letters away from the prompt the word for typing may stand.
const NEAR: usize = 40;
/// Words that a shortened prompt keeps at least.
const LEAST_KEPT: usize = 6;
const LEAST_PROMPT: usize = 12;
const LONGEST_QUOTED: usize = 160;
const LONGEST_TYPED: usize = 90;

const HEAD: &str = "The request asks to show its own prompt being typed, so the words typed in the film must be the user's message (cut with an ellipsis if it is long, never replaced)";

patterns_in_any_case! {
    OWN_WORDS = r"\b(?:this|my|that|these|the same)\s+(?:exact\s+|very\s+|own\s+|actual\s+|same\s+)?(?:prompts?|requests?|messages?|words|brief|instructions?)\b|\bthe\s+(?:prompt|request|message|words|text)\s+(?:i|i've|i have)\s+(?:just\s+)?(?:typed|wrote|written|sent|gave|entered|pasted)\b|\bwhat\s+i\s+(?:just\s+)?(?:typed|wrote|sent|asked)\b";
    TYPING = r"\b(?:typ(?:e|es|ed|ing)|enter(?:s|ed|ing)?|writ(?:e|es|ing)|written|wrote|past(?:e|es|ed|ing))\b";
    IS_GIVEN_THERE = "^\\s*[:\"'“‘«]";
    IS_PROMPT = r"prompt|typed";
}

patterns! {
    LITERAL = r#"^\s*("(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`(?:[^`\\$]|\\.)*`)"#;
    PLUS = r"^\s*\+";
    NAME = r"^\s*([A-Za-z_$][\w$]*)\s*[,})\]\n]";
    NAMED = r"\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=";
    COMPOSER = r"\bcomposer\s*(?:\(|:)\s*\{(?:[^{}]*[,\s])?text\s*:";
    TYPEWRITER = r"\btypewriter\s*\(";
    ESCAPE = r"\\(?:u\{([0-9a-fA-F]+)\}|u([0-9a-fA-F]{4})|x([0-9a-fA-F]{2})|([\s\S]))";
    ELLIPSIS = r"(?:…|\.{3})\s*$";
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    /// For the critic.
    pub fact: Option<String>,
    pub found: Option<Measured>,
}

/// What the scripts type, held against the last of the messages that asks to be typed itself.
pub fn about_typing(messages: &[String], scripts: &[String]) -> Typed {
    let Some(message) = messages.iter().rev().find(|message| asks(message)) else {
        return Typed::default();
    };
    let typed = TypedWords::of(scripts);
    let is_message = |words: &String| is_the_message(words, message);
    if typed.all().any(is_message) {
        return Typed {
            fact: Some(format!("{HEAD}. Uncut read the scripts: they are.")),
            found: None,
        };
    }
    let shown: Vec<_> = typed.shown().take(2).collect();
    if shown.is_empty() {
        return Typed {
            fact: Some(format!(
                "{HEAD}. Uncut found no typed prompt in the scripts: read the words on the frames and compare them with <request>."
            )),
            found: None,
        };
    }
    let shown: Vec<_> = shown
        .iter()
        .map(|words| format!("\"{}\"", cut(&one_line(words), LONGEST_TYPED)))
        .collect();
    let message = cut(&one_line(message), LONGEST_QUOTED);
    let what = format!(
        "The request asks to show its own prompt being typed, but the film types {}. Type the user's own words, and send the same ones: \"{message}\"",
        shown.join(" and ")
    );
    Typed {
        fact: None,
        found: Some(Measured {
            kind: "invented".to_string(),
            rule: "typed-prompt".to_string(),
            what,
            is_hard: true,
            is_finding: true,
            ..Measured::default()
        }),
    }
}

/// Whether a message wants its own words typed, and not others that it gives there.
fn asks(message: &str) -> bool {
    clauses(message).any(|clause| {
        OWN_WORDS.find_iter(clause).any(|own| {
            let (before, after) = (&clause[..own.start()], &clause[own.end()..]);
            let near = last_letters(before, NEAR)
                .chars()
                .chain(own.as_str().chars());
            let near: String = near.chain(after.chars().take(NEAR)).collect();
            !is_negated(before) && !IS_GIVEN_THERE.is_match(after) && TYPING.is_match(&near)
        })
    })
}

fn last_letters(text: &str, count: usize) -> &str {
    let start = text.char_indices().rev().nth(count - 1);
    &text[start.map_or(0, |(at, _)| at)..]
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Without what a change of the writing may change.
fn plain(text: &str) -> String {
    let same = |letter: char| match letter {
        '‘' | '’' | 'ʼ' => '\'',
        '“' | '”' => '"',
        '‐'..='―' => '-',
        letter => letter,
    };
    let text: String = text.to_lowercase().chars().map(same).collect();
    let end = |letter: char| letter.is_whitespace() || ".!?,;:…".contains(letter);
    one_line(&text).trim_end_matches(end).to_string()
}

/// The same words, or their beginning with an ellipsis.
fn is_the_message(words: &str, message: &str) -> bool {
    let (typed, asked) = (plain(words), plain(message));
    let count = |text: &str| text.split(' ').count();
    let is_shortened = ELLIPSIS.is_match(words)
        && asked.starts_with(&typed)
        && count(&typed) >= LEAST_KEPT.min(count(&asked));
    !typed.is_empty() && (typed == asked || is_shortened)
}

/// Texts of scripts that somebody seems to type.
#[derive(Default)]
struct TypedWords {
    /// In a composer of Uncut's own parts.
    of_composers: BTreeSet<String>,
    /// Under a name like a prompt's.
    of_names: BTreeSet<String>,
    /// Written out letter by letter: titles are too.
    others: BTreeSet<String>,
}

impl TypedWords {
    fn of(scripts: &[String]) -> Self {
        let mut typed = Self::default();
        for script in scripts {
            let named = NAMED.captures_iter(script).filter_map(|found| {
                let rest = &script[found.get(0)?.end()..];
                Some((found[1].to_string(), literal(rest)?))
            });
            let named: HashMap<_, _> = named.collect();
            let value = |rest: &str| {
                let name = || named.get(&NAME.captures(rest)?[1]).cloned();
                literal(rest).or_else(name)
            };
            let after = |pattern: &uncut_compat::pattern::Regex| {
                let found = pattern.find_iter(script);
                let words = found.filter_map(|found| value(&script[found.end()..]));
                words.collect::<Vec<_>>()
            };
            typed.of_composers.extend(after(&COMPOSER));
            typed.others.extend(after(&TYPEWRITER));
            let prompts = named.into_iter().filter(|(name, words)| {
                let is_long = words.chars().count() >= LEAST_PROMPT && words.contains(' ');
                is_long && IS_PROMPT.is_match(name)
            });
            typed.of_names.extend(prompts.map(|(_, words)| words));
        }
        typed
    }

    fn all(&self) -> impl Iterator<Item = &String> {
        let lists = [&self.of_composers, &self.of_names, &self.others];
        lists.into_iter().flatten()
    }

    /// Those that are certainly a prompt.
    fn shown(&self) -> impl Iterator<Item = &String> {
        match self.of_composers.is_empty() {
            true => self.of_names.iter(),
            false => self.of_composers.iter(),
        }
    }
}

/// The text that a script begins with, also when it is put together from several. None when a part
/// of it isn't written there.
fn literal(mut rest: &str) -> Option<String> {
    let mut text = String::new();
    loop {
        let found = LITERAL.captures(rest)?;
        text += &unescaped(&found[1][1..found[1].len() - 1]);
        rest = &rest[found.get(0)?.end()..];
        let Some(plus) = PLUS.find(rest) else {
            return Some(text).filter(|text| !text.trim().is_empty());
        };
        rest = &rest[plus.end()..];
    }
}

fn unescaped(text: &str) -> String {
    let letter = |found: &uncut_compat::pattern::Captures| {
        let code = (1..=3).find_map(|group| found.get(group));
        let code = code.and_then(|code| u32::from_str_radix(code.as_str(), 16).ok());
        if let Some(letter) = code.and_then(char::from_u32) {
            return letter.to_string();
        }
        match found.get(4).map_or("", |letter| letter.as_str()) {
            "n" | "r" | "t" => " ".to_string(),
            letter => letter.to_string(),
        }
    };
    ESCAPE.replace_all(text, letter).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &str =
        "Make a launch film for Uncut. Show me typing this prompt, it’s the hook.";

    fn about(message: &str, script: &str) -> Typed {
        about_typing(&[message.to_string()], &[script.to_string()])
    }

    #[test]
    fn made_up_words_in_a_composer_are_a_blocker_and_the_message_is_not() {
        let made_up = "const ask = 'Cut a travel film, ' + 'on the beat';
            return ui.composer({ w: 900, typeAt: 0.4, text: ask, sendAt: 3 });";
        let found = about(MESSAGE, made_up).found.unwrap();
        assert!(found.is_hard && found.rule == "typed-prompt");
        assert!(
            found
                .what
                .contains("types \"Cut a travel film, on the beat\"")
        );
        assert!(found.what.contains("\"Make a launch film for Uncut."));
        let real = "ui.editor({ agent: { composer: { text: \"Make a launch film for Uncut. Show me typing this prompt, it\\u2019s the hook.\", typeAt: 1 } } })";
        let short = "const PROMPT = `Make a launch film for Uncut. Show…`;
            text({ text: typewriter(PROMPT, t, 24) })";
        for script in [real, short] {
            let typed = about(MESSAGE, script);
            assert_eq!(typed.found, None, "{script}");
            assert!(typed.fact.unwrap().ends_with("they are."), "{script}");
        }
        let unknown = about(MESSAGE, "text({ text: typewriter('Hello there', t, 24) })");
        assert!(unknown.found.is_none() && unknown.fact.unwrap().contains("no typed prompt"));
    }

    #[test]
    fn only_a_message_that_asks_for_its_own_words_counts() {
        let script = "ui.composer({ text: 'Add a title to this' })";
        for message in [
            "Make a launch film for Uncut",
            "Show somebody typing a prompt",
            "Don't show me typing this prompt",
            "Type this prompt: 'Add a title'",
        ] {
            assert_eq!(about(message, script), Typed::default(), "{message}");
        }
        assert!(
            about("Open on what I typed being written out", script)
                .found
                .is_some()
        );
    }
}
