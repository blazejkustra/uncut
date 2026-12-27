//! The page a reviewer gets: one HTML file with the video in it. It loads nothing and sends
//! nothing. The project's words go in as inert JSON and are shown as text.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uncut_engine::Page;

pub(super) const ENDING: &str = "html";

const PAGE: &str = include_str!("../../assets/review/page.html");
const STYLE: &str = include_str!("../../assets/review/page.css");
const SCRIPT: &str = include_str!("../../assets/review/page.js");

pub(super) fn page_of(review: &Value) -> Page {
    let policy = format!(
        "default-src 'none'; script-src {}; style-src {}; \
         media-src blob:; base-uri 'none'; form-action 'none'",
        hash(SCRIPT),
        hash(STYLE)
    );
    let title = review["project"].as_str().unwrap_or_default();
    let filled = [
        ("{{policy}}", policy.as_str()),
        ("{{title}}", &escaped(title)),
        ("{{style}}", STYLE),
        ("{{script}}", SCRIPT),
        ("{{review}}", &inert(review)),
    ];
    Page {
        before: fill(PAGE, &filled),
        after: "</body>\n</html>\n".into(),
        around: (
            r#"<script type="text/plain" class="piece">"#.into(),
            "</script>\n".into(),
        ),
    }
}

/// Each place once, so that a name in a project can't be taken for one.
fn fill(page: &str, filled: &[(&str, &str)]) -> String {
    let next = filled
        .iter()
        .filter_map(|(place, text)| Some((page.find(place)?, place, text)));
    match next.min_by_key(|(at, ..)| *at) {
        Some((at, place, text)) => {
            let rest = fill(&page[at + place.len()..], filled);
            format!("{}{text}{rest}", &page[..at])
        }
        None => page.to_owned(),
    }
}

fn hash(text: &str) -> String {
    format!("'sha256-{}'", STANDARD.encode(Sha256::digest(text)))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// JSON that can't close the element it stands in.
fn inert(value: &Value) -> String {
    value
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_projects_words_are_never_markup() {
        let name = r#"</script><img src=x onerror="alert(1)"> {{script}}"#;
        let page = page_of(&json!({ "project": name })).before;
        assert!(!page.contains("<img"), "{page}");
        assert_eq!(page.matches(SCRIPT).count(), 1);
        assert!(page.contains(&hash(SCRIPT)) && !page.contains("{{policy}}"));
    }
}
