//! A template as text: its file with a small head, and the places such as `{{footage|nothing yet}}`
//! that are filled from a project.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use uncut_protocol::TemplateInfo;

pub const LONGEST_BODY: usize = 40_000;
const LONGEST_NAME: usize = 80;
const LONGEST_DESCRIPTION: usize = 300;

/// The names a template may ask for, and what stands there when the project has nothing to say.
pub const MISSING: [(&str, &str); 22] = [
    ("project", "[the project's name]"),
    ("product", "[the product's name]"),
    (
        "media",
        "[no media imported yet: import your footage, screenshots and song]",
    ),
    ("footage", "[no footage or images imported yet]"),
    ("footage-kind", "footage"),
    ("music", "[no song imported yet]"),
    (
        "tempo",
        "[tempo not measured yet: analyse the song's beats first (media_analyze with the beats analyzer) and use the tempo it finds]",
    ),
    (
        "drop",
        "[drop not known yet: find it in the song's beat analysis (media_analyze with the beats analyzer); if the song has no clear drop, use its strongest downbeat]",
    ),
    (
        "beats",
        "[beat count not known yet: analyse the song's beats first (media_analyze with the beats analyzer)]",
    ),
    ("kit", "[no brand kit picked for this project]"),
    ("canvas", "[the canvas size and frame rate]"),
    ("length", "[length not set yet]"),
    (
        "palette",
        "[no brand kit colours: take the colours from the screenshots]",
    ),
    (
        "fonts",
        "[no fonts in the kit: match the screenshots' type]",
    ),
    ("logos", "[no logo files in the kit]"),
    (
        "screens",
        "[no UI screenshots in the kit: add some to the brand kit so the interface can be rebuilt from them]",
    ),
    (
        "look",
        "[the kit has no notes on the interface: take radii, borders, spacing and labels from the screenshots]",
    ),
    ("avoid", "[the kit lists no don'ts]"),
    ("tagline", "[no tagline in the kit]"),
    ("url", "[no URL in the kit]"),
    (
        "claude-mark",
        "[no claude-mark.svg in the kit: the model's name alone, no icon]",
    ),
    (
        "grid",
        "[no beat analysis of the song yet: analyse its beats first (media_analyze with the beats analyzer) and build the grid from the measured tempo, downbeats and drop]",
    ),
];

static PLACE: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = r"\\\{\{|\{\{\s*([a-z][a-z0-9-]*)\s*(?:\|([^{}]*))?\}\}";
    Regex::new(pattern).expect("a valid pattern")
});

fn without_quotes(text: &str) -> &str {
    let inside = |quote: char| text.strip_prefix(quote)?.strip_suffix(quote);
    inside('"').or_else(|| inside('\'')).unwrap_or(text)
}

fn cut(text: &str, most: usize) -> String {
    text.chars()
        .take(most)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Without a head the whole text is the body.
pub fn read(text: &str, id: &str) -> TemplateInfo {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let head = text.strip_prefix("---\n");
    let split = head.and_then(|rest| rest.split_once("\n---"));
    let split = split.filter(|(_, after)| after.trim_start_matches([' ', '\t']).starts_with('\n'));
    let (head, body) = split.unwrap_or(("", &text));
    let field = |name: &str| {
        let mut lines = head.lines().filter_map(|line| line.split_once(':'));
        let found = lines.find(|(key, _)| key.trim().eq_ignore_ascii_case(name));
        found.map(|(_, value)| without_quotes(value.trim()).to_string())
    };
    let name = cut(&field("name").unwrap_or_default(), LONGEST_NAME);
    let body = body
        .trim_start_matches([' ', '\t'])
        .trim_start_matches('\n');
    TemplateInfo {
        id: id.to_string(),
        name: match name.is_empty() {
            true => id.to_string(),
            false => name,
        },
        description: cut(
            &field("description").unwrap_or_default(),
            LONGEST_DESCRIPTION,
        ),
        body: body.chars().take(LONGEST_BODY).collect(),
        builtin: None,
        film: None,
    }
}

pub fn write(template: &TemplateInfo) -> String {
    let line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "---\nname: {}\ndescription: {}\n---\n\n{}\n",
        cut(&line(&template.name), LONGEST_NAME),
        cut(&line(&template.description), LONGEST_DESCRIPTION),
        template.body.trim_start_matches('\n').trim_end(),
    )
}

/// The text with its places filled, and the ones the project has nothing for. An unknown name stays
/// as it is written.
pub fn fill(body: &str, values: &BTreeMap<&'static str, String>) -> (String, Vec<String>) {
    let mut missing: Vec<String> = Vec::new();
    let text = PLACE.replace_all(body, |found: &Captures| {
        let Some(name) = found.get(1).map(|name| name.as_str()) else {
            return "{{".to_string();
        };
        let mut known = MISSING.iter();
        let Some((_, note)) = known.find(|(key, _)| *key == name) else {
            return found[0].to_string();
        };
        if let Some(value) = values.get(name).filter(|value| !value.is_empty()) {
            return value.clone();
        }
        if !missing.iter().any(|known| known == name) {
            missing.push(name.to_string());
        }
        let fallback = found.get(2).map(|text| text.as_str().trim());
        fallback.unwrap_or(note).to_string()
    });
    (text.trim().to_string(), missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brief_is_filled_and_says_what_is_missing() {
        let body = "For {{product|the product}}: {{ kit }} \\{{kit}} {{unknown}} {{url|none}}";
        let values = BTreeMap::from([("product", "Acme".to_string())]);
        let (text, missing) = fill(body, &values);
        assert_eq!(
            text,
            "For Acme: [no brand kit picked for this project] {{kit}} {{unknown}} none"
        );
        assert_eq!(missing, ["kit", "url"]);
    }

    #[test]
    fn a_file_is_read_back_as_it_was_saved() {
        let template = TemplateInfo {
            id: "reel".into(),
            name: "My: reel".into(),
            description: "Fast".into(),
            body: "Cut {{footage}}\n\n---\nEnd".into(),
            ..TemplateInfo::default()
        };
        assert_eq!(
            read(&write(&template), "reel").body.trim_end(),
            template.body
        );
        assert_eq!(read(&write(&template), "reel").name, "My: reel");
        assert_eq!(read("Only words", "words").name, "words");
    }
}
