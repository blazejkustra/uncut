//! The font files behind the typefaces of a page on the web.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::trouble;
use uncut_protocol::BrandFile;
use url::Url;

use super::import::KitAt;
use super::shape::is_font;
use super::shelf::LARGEST_FONT;
use crate::agents::download::{ending_of, follow, safe_name, write};
use crate::sounds::web::{Web, content_type};

const UPRIGHT: f64 = 400.0;

struct Patterns {
    face: Regex,
    family: Regex,
    weight: Regex,
    slanted: Regex,
    range: Regex,
    file: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    let pattern = |text| Regex::new(text).expect("a valid pattern");
    Patterns {
        face: pattern(r"(?is)@font-face\s*\{([^}]*)\}"),
        family: pattern(r#"(?i)font-family\s*:\s*["']?([^"';]+)"#),
        weight: pattern(r"(?i)font-weight\s*:\s*(\d+)(?:\s+(\d+))?"),
        slanted: pattern(r"(?i)font-style\s*:\s*(?:italic|oblique)"),
        range: pattern(r"(?i)unicode-range\s*:\s*([^;]+)"),
        file: pattern(r#"(?i)url\(\s*["']?([^"')]+\.(?:woff2|woff|ttf|otf)(?:[?#][^"')]*)?)"#),
    }
});

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    family: String,
    url: Url,
    /// How far its weight is from that of plain text.
    distance: f64,
}

/// The upright faces that a style sheet declares, without those for other alphabets.
pub fn faces(styles: &str, sheet: &Url) -> Vec<Face> {
    let blocks = PATTERNS.face.captures_iter(styles);
    blocks.filter_map(|block| face(&block[1], sheet)).collect()
}

fn face(block: &str, sheet: &Url) -> Option<Face> {
    let range = PATTERNS.range.captures(block);
    let is_latin = range.is_none_or(|range| {
        let range = range[1].to_uppercase();
        range.contains("U+0-") || range.contains("U+00-") || range.contains("U+0000-")
    });
    if !is_latin || PATTERNS.slanted.is_match(block) {
        return None;
    }
    let number = |text: regex::Match| text.as_str().parse::<f64>().ok();
    let weight = PATTERNS.weight.captures(block).and_then(|found| {
        let least = number(found.get(1)?)?;
        Some((least, found.get(2).and_then(number).unwrap_or(least)))
    });
    let (least, most) = weight.unwrap_or((UPRIGHT, UPRIGHT));
    Some(Face {
        family: PATTERNS.family.captures(block)?[1].trim().to_owned(),
        url: sheet.join(&PATTERNS.file.captures(block)?[1]).ok()?,
        distance: (UPRIGHT - UPRIGHT.clamp(least, most.max(least))).abs(),
    })
}

/// Brings one file for each family into the kit. A family whose file can't be had stays a name.
pub async fn bring(
    into: &KitAt<'_>,
    web: &Web,
    families: &[String],
    faces: &[Face],
    folder: &Path,
) -> Vec<BrandFile> {
    let mut files = Vec::new();
    for family in families {
        let of_family = faces
            .iter()
            .filter(|face| face.family.eq_ignore_ascii_case(family));
        let plainest = of_family.min_by(|a, b| a.distance.total_cmp(&b.distance));
        let Some(face) = plainest else { continue };
        match font(into, web, family, face, folder).await {
            Ok(file) => files.push(file),
            Err(problem) => tracing::debug!("the font {family} was left out: {problem}"),
        }
    }
    files
}

async fn font(
    into: &KitAt<'_>,
    web: &Web,
    family: &str,
    face: &Face,
    folder: &Path,
) -> Result<BrandFile, String> {
    let (response, url) = follow(web, face.url.as_str()).await?;
    if response.status() != 200 {
        return Err("it isn't there".into());
    }
    let ending = ending_of(&content_type(&response), &url);
    let ending = ending.filter(|ending| is_font(&format!("a.{ending}")));
    let ending = ending.ok_or("it isn't a font")?;
    let (part, _) = write(response, folder, LARGEST_FONT).await?;
    let file = folder.join(format!("{}.{ending}", safe_name(family)));
    part.persist(&file)
        .map_err(|error| trouble::reason(&error.error))?;
    let file = into.add(&file)?;
    Ok(BrandFile {
        family: Some(family.to_owned()),
        ..file
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plain_latin_face_of_a_family_is_found() {
        let sheet = Url::parse("https://acme.dev/css/site.css").unwrap();
        let styles = r#"
@font-face{font-family:"Acme Sans";font-weight:700;src:url(bold.woff2) format("woff2")}
@font-face{font-family:'Acme Sans';font-weight:300 500;src:local("x"),url("../fonts/plain.woff2?v=2") format("woff2");unicode-range:U+0000-00FF,U+0131}
@font-face{font-family:'Acme Sans';font-weight:400;src:url(greek.woff2);unicode-range:U+0370-03FF}
@font-face{font-family:'Acme Sans';font-style:italic;src:url(italic.woff2)}"#;
        let found = faces(styles, &sheet);
        let found: Vec<_> = found
            .iter()
            .map(|face| (face.url.path(), face.distance))
            .collect();
        assert_eq!(
            found,
            [("/css/bold.woff2", 300.0), ("/fonts/plain.woff2", 0.0)]
        );
    }
}
