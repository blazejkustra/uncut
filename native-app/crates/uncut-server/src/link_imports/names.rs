//! What an import from a link is called, and which links there can be one from.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::text::{composed, first_units, is_white_space, trim, utf16_len};
use url::Url;

const LONGEST_LINK: usize = 2048;
const LONGEST_NAME: usize = 80;
/// A name isn't cut at a word when that leaves less than this.
const SHORTEST_CUT: usize = 40;

static LETTER: LazyLock<Regex> = LazyLock::new(|| compiled(r"[\p{L}\p{N}]"));
static OTHER_THAN_NAMES: LazyLock<Regex> = LazyLock::new(|| compiled(r"[^\p{L}\p{N} ._()-]+"));

#[allow(clippy::expect_used)]
fn compiled(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a pattern that is written here")
}

/// The link as it is asked for, or in words why it can't be.
pub fn checked_link(text: &str) -> Result<String, &'static str> {
    let text = trim(text);
    if text.is_empty() {
        return Err("Paste a link first.");
    }
    if utf16_len(text) > LONGEST_LINK {
        return Err("That link is too long.");
    }
    let not_a_link = "That isn't a link. It should start with https://";
    let url = Url::parse(text).map_err(|_| not_a_link)?;
    if !["http", "https"].contains(&url.scheme()) {
        return Err("Only http and https links can be imported.");
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("That link has no site in it.");
    }
    if !url.username().is_empty() || url.password().is_some_and(|word| !word.is_empty()) {
        return Err("Links with a user name or password in them can't be imported.");
    }
    Ok(url.into())
}

/// The title as the name of a media, with a number when the project has it.
pub fn media_name(title: Option<&str>, taken: &HashSet<String>) -> String {
    let title = title.unwrap_or_default();
    let is_space = |letter: char| is_white_space(letter) || letter < ' ' || letter == '\u{7f}';
    let mut name = words(title, is_space);
    if utf16_len(&name) > LONGEST_NAME {
        let cut = first_units(&name, LONGEST_NAME);
        let whole_words = cut.rsplit_once(' ').map(|(words, _)| words);
        let whole_words = whole_words.filter(|words| utf16_len(words) >= SHORTEST_CUT);
        name = whole_words.unwrap_or(&cut).to_owned();
    }
    if !LETTER.is_match(&name) {
        name = "Imported link".into();
    }
    let mut numbers = 2..;
    let mut free = name.clone();
    while taken.contains(&free) {
        free = format!("{name} {}", numbers.next().unwrap_or(0));
    }
    free
}

/// The title as the name of a file: never hidden, and never a way to another folder.
pub fn file_stem(title: Option<&str>) -> String {
    let title = composed(title.unwrap_or_default());
    let plain = OTHER_THAN_NAMES.replace_all(&title, " ");
    let plain = words(&plain, is_white_space);
    let visible =
        plain.trim_start_matches(|letter| is_white_space(letter) || ".-".contains(letter));
    let short = first_units(trim(visible), LONGEST_NAME);
    let stem = short.trim_end_matches(|letter| is_white_space(letter) || letter == '.');
    if LETTER.is_match(stem) { stem } else { "link" }.to_owned()
}

fn words(text: &str, is_space: impl Fn(char) -> bool) -> String {
    let words = text.split(is_space).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_to_sites_without_a_password_are_taken() {
        let ok = |link| checked_link(link).unwrap();
        assert_eq!(
            ok("  https://example.com/watch?v=abc  "),
            "https://example.com/watch?v=abc"
        );
        assert_eq!(ok("http://Example.com"), "http://example.com/");
        let long = format!("https://example.com/{}", "a".repeat(3000));
        for bad in [
            "",
            "   ",
            "example.com/video",
            "file:///etc/passwd",
            "ftp://example.com/a",
            "javascript:alert(1)",
            "-o/tmp/x",
            "--exec=rm",
            "https://user:pw@example.com/v",
            "https://user@example.com/v",
            "https://:pw@example.com/v",
            &long,
        ] {
            assert!(checked_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_media_is_named_after_the_title() {
        let name = |title: &str| media_name(Some(title), &HashSet::new());
        assert_eq!(name("  My   trip\nto Kraków "), "My trip to Kraków");
        assert_eq!(name("!!!"), "Imported link");
        assert_eq!(media_name(None, &HashSet::new()), "Imported link");
        assert_eq!(name(&"word ".repeat(40)).len(), 79);
        assert_eq!(name(&"x".repeat(100)).len(), 80);
        let taken = ["Clip", "Clip 2"].map(String::from).into();
        assert_eq!(media_name(Some("Clip"), &taken), "Clip 3");
    }

    #[test]
    fn a_file_is_never_named_out_of_its_folder() {
        let stem = |title: &str| file_stem(Some(title));
        assert_eq!(stem("../../etc/passwd"), "etc passwd");
        assert_eq!(stem("a/b:c*d?e"), "a b c d e");
        assert_eq!(stem(".hidden"), "hidden");
        assert_eq!(stem("Kraków — day 1 (4K)"), "Kraków day 1 (4K)");
        assert_eq!(stem("///"), "link");
        assert_eq!(file_stem(None), "link");
        assert_eq!(stem(&"x".repeat(300)).len(), 80);
        assert_eq!(stem("a\0b\n..\u{202e}c"), "a b .. c");
    }
}
