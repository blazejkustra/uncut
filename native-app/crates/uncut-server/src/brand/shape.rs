//! What a kit and a skill may hold. Files from other hands are read as far as they make sense.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use uncut_compat::text::{decomposed_to_plain, first_units, trim};
use uncut_protocol::{
    BrandColour, BrandFont, BrandKit, BrandLogos, BrandScope, BrandSkill, BrandStyle, StyleColour,
};

pub const FONT_ENDINGS: [&str; 2] = ["ttf", "otf"];
pub const LOGO_ENDINGS: [&str; 6] = ["svg", "png", "jpg", "jpeg", "webp", "gif"];
pub const FILE_ENDINGS: [&str; 11] = [
    "svg", "png", "jpg", "jpeg", "webp", "gif", "ttf", "otf", "mp4", "mov", "webm",
];
const LONGEST_SLUG: usize = 48;

static ID: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[a-z0-9][a-z0-9-]{0,63}\z"));
static FILE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\A[A-Za-z0-9][A-Za-z0-9._ -]{0,100}\.[A-Za-z0-9]{1,8}\z"));
static HEX: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})\z"));

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

pub fn is_id(id: &str) -> bool {
    ID.is_match(id)
}

pub fn is_file_name(name: &str) -> bool {
    FILE.is_match(name)
}

pub fn ending_of(name: &str) -> String {
    let ending = Path::new(name).extension().unwrap_or_default();
    ending.to_string_lossy().to_ascii_lowercase()
}

pub fn is_font(name: &str) -> bool {
    FONT_ENDINGS.contains(&&*ending_of(name))
}

pub fn is_logo(name: &str) -> bool {
    LOGO_ENDINGS.contains(&&*ending_of(name))
}

/// An id out of a name.
pub fn slug(name: &str, otherwise: &str) -> String {
    let is_accent = |letter: &char| ('\u{300}'..='\u{36f}').contains(letter);
    let mut slug = String::new();
    let lower = name.to_lowercase();
    for letter in decomposed_to_plain(&lower)
        .chars()
        .filter(|one| !is_accent(one))
    {
        if letter.is_ascii_lowercase() || letter.is_ascii_digit() {
            slug.push(letter);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(LONGEST_SLUG).collect();
    if slug.is_empty() {
        otherwise.to_string()
    } else {
        slug
    }
}

/// `#rrggbb` in small letters.
pub fn hex(text: &str) -> Option<String> {
    let text = trim(text);
    if !HEX.is_match(text) {
        return None;
    }
    let digits = text[1..].to_ascii_lowercase();
    Some(match digits.len() {
        3 => digits.chars().fold("#".into(), |mut hex: String, digit| {
            hex.extend([digit, digit]);
            hex
        }),
        _ => format!("#{digits}"),
    })
}

fn text(value: &Value, most: usize) -> String {
    first_units(value.as_str().unwrap_or_default(), most)
}

fn some(value: &Value, most: usize) -> Option<String> {
    let text = trim(&text(value, most)).to_string();
    (!text.is_empty()).then_some(text)
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn texts(value: &Value, count: usize, most: usize) -> Vec<String> {
    let texts = list(value).filter_map(Value::as_str);
    let texts = texts.filter(|text| !trim(text).is_empty()).take(count);
    texts.map(|text| first_units(text, most)).collect()
}

fn file(value: &Value) -> Option<String> {
    let name = value.as_str()?;
    is_file_name(name).then(|| name.to_string())
}

fn style(raw: &Value) -> Option<BrandStyle> {
    raw.as_object()?;
    let palette = list(&raw["palette"]).filter_map(|colour| {
        let hex = hex(colour.as_str().or_else(|| colour["hex"].as_str())?)?;
        let role = some(&colour["role"], 60);
        Some(StyleColour { hex, role })
    });
    Some(BrandStyle {
        source: some(&raw["source"], 400),
        palette: palette.take(16).collect(),
        typography: text(&raw["type"], 2000),
        shot_lengths: text(&raw["shotLengths"], 2000),
        transitions: text(&raw["transitions"], 2000),
        camera: text(&raw["camera"], 2000),
        grain: text(&raw["grain"], 2000),
        notes: some(&raw["notes"], 4000),
    })
}

fn colour(raw: &Value) -> Option<BrandColour> {
    Some(BrandColour {
        hex: hex(raw["hex"].as_str()?)?,
        role: some(&raw["role"], 60).unwrap_or_else(|| "accent".into()),
        name: some(&raw["name"], 60),
    })
}

fn font(raw: &Value) -> Option<BrandFont> {
    let weight = raw["weight"].as_f64();
    let weight = weight.filter(|weight| (100.0..=900.0).contains(weight));
    Some(BrandFont {
        family: some(&raw["family"], 80)?,
        role: some(&raw["role"], 40).unwrap_or_else(|| "body".into()),
        weight: weight.map(|weight| weight.round() as u16),
        file: file(&raw["file"]).filter(|name| is_font(name)),
    })
}

pub fn kit(raw: &Value, scope: BrandScope, id: &str) -> Option<BrandKit> {
    raw.as_object()?;
    let logos = &raw["logos"];
    let examples = texts(&raw["examples"], 24, 300).into_iter();
    Some(BrandKit {
        id: id.to_string(),
        name: some(&raw["name"], 80).unwrap_or_else(|| id.to_string()),
        scope,
        logos: BrandLogos {
            light: file(&logos["light"]),
            dark: file(&logos["dark"]),
            mark: file(&logos["mark"]),
        },
        colors: list(&raw["colors"]).filter_map(colour).take(24).collect(),
        fonts: list(&raw["fonts"]).filter_map(font).take(8).collect(),
        about: some(&raw["about"], 2000),
        tone: text(&raw["tone"], 4000),
        taglines: texts(&raw["taglines"], 20, 200),
        urls: texts(&raw["urls"], 20, 300),
        dos: texts(&raw["dos"], 40, 400),
        donts: texts(&raw["donts"], 40, 400),
        examples: examples.filter(|name| is_file_name(name)).collect(),
        style: style(&raw["style"]),
        updated_at: some(&raw["updatedAt"], 40),
    })
}

pub fn skill(raw: &Value, scope: BrandScope, id: &str) -> Option<BrandSkill> {
    raw.as_object()?;
    Some(BrandSkill {
        id: id.to_string(),
        name: some(&raw["name"], 80).unwrap_or_else(|| id.to_string()),
        scope,
        description: text(&raw["description"], 300),
        body: text(&raw["body"], 20_000),
        updated_at: some(&raw["updatedAt"], 40),
        ..BrandSkill::default()
    })
}
