//! Texts that look like secrets, and web addresses that could carry data out.

use percent_encoding::percent_decode_str;
use regex::Regex;
use uncut_compat::text::{is_white_space, utf16_len};
use url::Url;

use crate::js::{patterns, patterns_in_any_case};

const KNOWN_SECRET: &str = r"(?:sk-(?:ant-)?[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[abposr]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{30,}|eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}|-----BEGIN|ssh-(?:rsa|ed25519) AAAA)";

/// It ends where the shell would go on, so that a card never hides a pipe or a next command, and it
/// never starts as a file to upload or an option does.
const VALUE: &str = r#"[^\s"'&;|<>()$`\\@\-][^\s"'&;|<>()$`\\]*"#;

const HIDDEN: &str = "•••";
const LONGEST_ADDRESS: usize = 200;

patterns! {
    KNOWN = KNOWN_SECRET;
    SHOWN = &format!("(?:sk_[A-Za-z0-9]{{16,}}|{KNOWN_SECRET})");
    CURL_USER = &format!(
        r#"(\bcurl\b[^;|\n]*?\s(?:-[a-zA-Z]*u\s*|--user[\s=]+)["']?[^\s:"']+:){VALUE}"#
    );
    TOKEN_RUN = r"[A-Za-z0-9_+\/=\-]{20,}";
    ENCODED_RUN = r"[A-Za-z0-9+=_\-]{40,}";
    FILE_ID = r"^[A-Za-z0-9_\-]{20,}$";
    WORD_END = r"[\w.\/\-]$";
}

patterns_in_any_case! {
    AUTH_HEADER = &format!(
        r#"\b(authorization["']?\s*[:=]\s*["']?(?:[A-Za-z][\w\-]*\s+)?){VALUE}"#
    );
    NAMED_SECRET = &format!(
        r#"([\w\-]*(?:api[\-_]?key|access[\-_]?key|secret(?:[\-_]?key)?|token|passw(?:or)?d)["']?\s*[:=]\s*["']?){VALUE}"#
    );
    GOOGLE = r"(?:^|\.)google\.com$";
}

/// At least 20 letters, digits and signs of tokens in a row, with a letter and a digit in them.
pub fn secretish(text: &str) -> Option<&str> {
    let has = |run: &str, is: fn(&char) -> bool| run.chars().any(|it| is(&it));
    let runs = TOKEN_RUN.find_iter(text).map(|run| run.as_str());
    let mut secrets =
        runs.filter(|run| has(run, char::is_ascii_digit) && has(run, char::is_ascii_alphabetic));
    secrets.next()
}

/// The text for a card, with what looks like a key hidden. The command itself stays whole.
pub fn hide_secrets(text: &str) -> String {
    let keep_name = format!("${{1}}{HIDDEN}");
    let text = AUTH_HEADER.replace_all(text, &keep_name);
    let text = hide(&text, &NAMED_SECRET, starts_a_name);
    let text = CURL_USER.replace_all(&text, &keep_name);
    hide(&text, &SHOWN, is_shown_value)
}

/// Hides what follows the first group of each match whose text before it is as asked.
fn hide(text: &str, pattern: &Regex, may_follow: fn(&str) -> bool) -> String {
    let mut hidden = String::with_capacity(text.len());
    let (mut kept, mut from) = (0, 0);
    while let Some(found) = pattern.captures_at(text, from) {
        let Some(whole) = found.get(0) else { break };
        if !may_follow(&text[..whole.start()]) {
            let step = text[whole.start()..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
            from = whole.start() + step;
            continue;
        }
        hidden.push_str(&text[kept..whole.start()]);
        hidden.push_str(found.get(1).map_or("", |name| name.as_str()));
        hidden.push_str(HIDDEN);
        kept = whole.end();
        from = whole.end();
    }
    hidden + &text[kept..]
}

fn starts_a_name(before: &str) -> bool {
    !before.ends_with(|last: char| last.is_ascii_alphanumeric() || last == '_' || last == '-')
}

/// Neither in a word or a path, nor where the name of a command goes.
fn is_shown_value(before: &str) -> bool {
    if WORD_END.is_match(before) {
        return false;
    }
    let words = before.trim_end_matches(is_white_space);
    let is_first_of_line = before[words.len()..].contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    !(words.is_empty() || is_first_of_line || words.ends_with([';', '|', '&', '(', '`']))
}

/// 40 or more signs of a token in a row, in upper and lower case with digits. Digests, UUIDs and
/// names with dashes are no such thing.
fn has_encoded_run(text: &str) -> bool {
    ENCODED_RUN.find_iter(text).any(|run| {
        let run = run.as_str();
        let has = |is: fn(&char) -> bool| run.chars().any(|it| is(&it));
        let is_hex = run.chars().all(|it| it.is_ascii_hexdigit() || it == '-');
        let dashes = run.matches('-').count();
        has(char::is_ascii_uppercase)
            && has(char::is_ascii_lowercase)
            && has(char::is_ascii_digit)
            && !is_hex
            && dashes * 8 <= run.len()
    })
}

/// Why opening this address may carry data out, or none for an ordinary page. What comes after `#`
/// isn't sent.
pub fn address_problem(address: &str) -> Option<&'static str> {
    let url = Url::parse(address).ok()?;
    let name = url.host_str().unwrap_or_default();
    let host = match url.port() {
        Some(port) => format!("{name}:{port}"),
        None => name.to_string(),
    };
    let search = match url.query() {
        None | Some("") => String::new(),
        Some(query) => format!("?{query}"),
    };
    let path = url.path();
    let sent = format!("{host}{path}{search}");
    let text = decoded(&format!("{path}{search}"));
    if utf16_len(&sent) > LONGEST_ADDRESS {
        return Some("The address is unusually long; it could carry data out.");
    }
    if KNOWN.is_match(&text) || KNOWN.is_match(&sent) {
        return Some("The address carries a secret-looking string.");
    }
    let without_ids = match GOOGLE.is_match(name) {
        true => without_file_ids(&decoded(path)) + &decoded(&search),
        false => text,
    };
    if has_encoded_run(&without_ids) {
        return Some("The address carries a long run of encoded data.");
    }
    let labels: Vec<&str> = name.split('.').collect();
    let own = &labels[..labels.len().saturating_sub(2)];
    let is_encoded = own.iter().any(|label| is_encoded_label(label));
    is_encoded.then_some("The address's host name carries a long encoded part.")
}

/// A long label of letters and digits. A name with dashes is no such thing.
fn is_encoded_label(label: &str) -> bool {
    let has = |is: fn(&char) -> bool| label.chars().any(|it| is(&it));
    label.len() >= 40
        || (label.len() >= 24
            && !label.contains('-')
            && has(char::is_ascii_digit)
            && has(char::is_ascii_alphabetic))
}

/// `decodeURIComponent` with `+` as a space. A text that can't be decoded stays.
fn decoded(text: &str) -> String {
    let spaced = text.replace('+', " ");
    let bytes = spaced.as_bytes();
    let is_escape = |at: usize| {
        let digits = bytes.get(at + 1..at + 3);
        digits.is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    };
    let mut escapes = (0..bytes.len()).filter(|at| bytes[*at] == b'%');
    if !escapes.all(is_escape) {
        return text.to_string();
    }
    match percent_decode_str(&spaced).decode_utf8() {
        Ok(decoded) => decoded.into_owned(),
        Err(_) => text.to_string(),
    }
}

/// A file's id in an address of Google's (`/d/<id>/`) is no data.
fn without_file_ids(path: &str) -> String {
    let mut parts: Vec<&str> = path.split('/').collect();
    let mut at = 1;
    while at + 1 < parts.len() {
        if parts[at] == "d" && FILE_ID.is_match(parts[at + 1]) {
            parts[at + 1] = "id";
            at += 1;
        }
        at += 1;
    }
    parts.join("/")
}
