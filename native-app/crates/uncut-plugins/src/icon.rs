//! A plugin's icon. Uncut draws only its shape in the colour of the text, and accepts nothing but
//! plain shapes, so that an icon stays an icon.

use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use regex::{Captures, Regex};

pub const MOST_BYTES: u64 = 32 * 1024;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";
const ELEMENTS: [&str; 17] = [
    "svg",
    "g",
    "path",
    "circle",
    "ellipse",
    "rect",
    "line",
    "polyline",
    "polygon",
    "defs",
    "lineargradient",
    "radialgradient",
    "stop",
    "mask",
    "clippath",
    "title",
    "desc",
];

static TAG: LazyLock<Regex> =
    LazyLock::new(|| compiled(r#"<\s*(/?)\s*([A-Za-z][\w:.\-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>"#));
static ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| compiled(r#"([^\s=/"']+)(?:\s*=\s*("[^"]*"|'[^']*'|[^\s"'>]+))?"#));
static ATTRIBUTE_NAME: LazyLock<Regex> = LazyLock::new(|| compiled(r"^[A-Za-z_][\w:.\-]*$"));
static DECLARATION: LazyLock<Regex> = LazyLock::new(|| compiled(r"^\s*<\?xml[^?]*\?>"));
static COMMENT: LazyLock<Regex> = LazyLock::new(|| compiled(r"(?s)<!--.*?-->"));
static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"(?i)&#x([0-9a-f]+);?|&#([0-9]+);?|&([a-z]+);"));
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| compiled(r#"(?i)url\((["']?#)?"#));
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| compiled(r"(?i)[a-z]+script:|data:"));

fn compiled(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is a constant")
}

/// The icon as a data address, or why it is refused.
pub fn check_icon(text: &str) -> Result<String, String> {
    if text.len() as u64 > MOST_BYTES {
        return Err(too_big());
    }
    let body = DECLARATION.replace(text.trim_start_matches('\u{feff}'), "");
    let body = COMMENT.replace_all(&body, "");
    if body.contains("<!") || body.contains("<?") {
        return Err("it has a DOCTYPE, an entity or a processing instruction".to_string());
    }
    let mut first = None;
    let mut has_namespace = false;
    for tag in TAG.captures_iter(&body) {
        let name = tag[2].to_lowercase();
        if !ELEMENTS.contains(&name.as_str()) {
            return Err(format!(
                "it has a <{}> element, and an icon has only shapes (path, circle, rect, g and \
                 the like)",
                &tag[2]
            ));
        }
        if !tag[1].is_empty() {
            continue;
        }
        has_namespace |= check_attributes(&name, &tag[3])?;
        first.get_or_insert(name);
    }
    if TAG.replace_all(&body, "").contains('<') {
        return Err(malformed());
    }
    if first.as_deref() != Some("svg") {
        return Err("it doesn't start with an <svg> element".to_string());
    }
    if !has_namespace {
        return Err(format!("its <svg> has no xmlns=\"{NAMESPACE}\""));
    }
    Ok(format!(
        "data:image/svg+xml;base64,{}",
        STANDARD.encode(uncut_compat::text::trim(text))
    ))
}

pub(crate) fn too_big() -> String {
    format!("it's bigger than {} KB", MOST_BYTES / 1024)
}

fn malformed() -> String {
    "it isn't well-formed SVG".to_string()
}

/// Whether one of them is the namespace of SVG.
fn check_attributes(element: &str, attributes: &str) -> Result<bool, String> {
    let mut has_namespace = false;
    for attribute in ATTRIBUTE.captures_iter(attributes) {
        let written = &attribute[1];
        if !ATTRIBUTE_NAME.is_match(written) {
            return Err(malformed());
        }
        let name = written.to_lowercase();
        let value = attribute.get(2).map_or("", |value| value.as_str());
        let value = plain(value.trim_matches(['"', '\'']));
        if name.starts_with("on") {
            return Err(format!("it has an event handler ({written})"));
        }
        if name.contains("href") {
            return Err("it has a link (href)".to_string());
        }
        if name == "style" {
            return Err(
                "it has a style attribute; use presentation attributes (fill, stroke) instead"
                    .to_string(),
            );
        }
        if leads_outside(&value) {
            return Err(format!("its {written} points outside the file"));
        }
        has_namespace |= element == "svg" && name == "xmlns" && value == NAMESPACE;
    }
    Ok(has_namespace)
}

fn leads_outside(value: &str) -> bool {
    let mut references = REFERENCE.captures_iter(value);
    references.any(|reference| reference.get(1).is_none()) || SCRIPT.is_match(value)
}

/// Without entities, spaces and control characters, which would hide an address.
pub(crate) fn plain(value: &str) -> String {
    let value = without_entities(&without_entities(value));
    let is_kept = |c: &char| !uncut_compat::text::is_white_space(*c) && !c.is_ascii_control();
    value.chars().filter(is_kept).collect()
}

fn without_entities(text: &str) -> String {
    let decoded = ENTITY.replace_all(text, |entity: &Captures<'_>| {
        let code = |group: usize, radix: u32| {
            let digits = entity.get(group)?;
            Some(u32::from_str_radix(digits.as_str(), radix))
        };
        match code(1, 16).or_else(|| code(2, 10)) {
            Some(code) => character(code.ok()),
            None => named(&entity[3]).map_or_else(|| entity[0].to_string(), str::to_string),
        }
    });
    decoded.into_owned()
}

fn character(code: Option<u32>) -> String {
    let character = code.filter(|code| *code > 0).and_then(char::from_u32);
    character.map(String::from).unwrap_or_default()
}

fn named(name: &str) -> Option<&'static str> {
    Some(match name.to_lowercase().as_str() {
        "colon" => ":",
        "tab" | "newline" => "",
        "lpar" => "(",
        "rpar" => ")",
        "sol" => "/",
        "quot" => "\"",
        "apos" => "'",
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        _ => return None,
    })
}
