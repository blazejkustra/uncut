//! What a page on the web shows of its brand: icons, logos, colours, typefaces and what it says it
//! is.

use std::fs;
use std::sync::LazyLock;

use regex::Regex;
use reqwest::Response;
use uncut_compat::text::hex;
use uncut_compat::trouble;
use uncut_protocol::{BrandColour, BrandPage, LogoSlot};
use url::Url;

use super::import::{Imported, KitAt};
use super::shape::is_logo;
use super::typefaces::{Face, bring, faces};
use crate::agents::download::{ending_of, follow, host_of, safe_name, write};
use crate::sounds::web::{Web, content_type, read as read_text};

const LARGEST_PAGE: usize = 4 * 1024 * 1024;
const LARGEST_PICTURE: u64 = 5 * 1024 * 1024;
const MOST_SHEETS: usize = 5;
const MOST_PICTURES: usize = 4;
const MOST_FONTS: usize = 3;

struct Patterns {
    tag: Regex,
    attribute: Regex,
    drawing: Regex,
    style: Regex,
    colour: Regex,
    family: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    let pattern = |text| Regex::new(text).expect("a valid pattern");
    Patterns {
        tag: pattern(r"(?is)<(link|img|meta)\b([^>]*)>"),
        attribute: pattern(r#"(?is)([a-z:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#),
        drawing: pattern(r"(?is)<svg\b[^>]*>.*?</svg>"),
        style: pattern(r"(?is)<style\b[^>]*>(.*?)</style>"),
        colour: pattern(r"(?i)#(?:[0-9a-f]{6}|[0-9a-f]{3})\b"),
        family: pattern(r#"(?i)font-family\s*:\s*["']?([a-z][a-z0-9 _-]{1,60})"#),
    }
});

const NO_FAMILIES: [&str; 16] = [
    "inherit",
    "initial",
    "unset",
    "sans-serif",
    "serif",
    "monospace",
    "system-ui",
    "ui-sans-serif",
    "ui-monospace",
    "arial",
    "helvetica",
    "segoe ui",
    "times new roman",
    "courier new",
    "georgia",
    "var",
];

struct Tag {
    name: String,
    attributes: Vec<(String, String)>,
}

impl Tag {
    fn get(&self, name: &str) -> &str {
        let found = self.attributes.iter().find(|(known, _)| known == name);
        found.map_or("", |(_, value)| value)
    }
}

fn plain(text: &str) -> String {
    let pairs = [
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&amp;", "&"),
    ];
    let text = pairs
        .iter()
        .fold(text.to_string(), |text, (from, to)| text.replace(from, to));
    text.trim().to_string()
}

fn tags(page: &str) -> Vec<Tag> {
    let found = PATTERNS.tag.captures_iter(page).map(|tag| {
        let attributes = PATTERNS.attribute.captures_iter(&tag[2]).map(|found| {
            let value = (2..5).find_map(|group| found.get(group));
            let value = value.map_or("", |value| value.as_str());
            (found[1].to_lowercase(), plain(value))
        });
        Tag {
            name: tag[1].to_lowercase(),
            attributes: attributes.collect(),
        }
    });
    found.collect()
}

#[derive(Debug, PartialEq)]
struct Picture {
    url: Url,
    slot: LogoSlot,
}

/// The drawn icon before the large one, and pictures called logo.
fn pictures(tags: &[Tag], page: &Url) -> Vec<Picture> {
    let link = |tag: &Tag, attribute| page.join(tag.get(attribute)).ok();
    let of = |rel: &str, is_drawn: bool| {
        let found = tags.iter().find(|tag| {
            let is_svg = tag.get("href").contains(".svg") || tag.get("type").contains("svg");
            tag.name == "link" && tag.get("rel").contains(rel) && (is_svg || !is_drawn)
        });
        found.and_then(|tag| link(tag, "href"))
    };
    let mark = of("icon", true)
        .or_else(|| of("apple-touch-icon", false))
        .or_else(|| of("icon", false));
    let mark = mark.map(|url| Picture {
        url,
        slot: LogoSlot::Mark,
    });
    let is_logo = |tag: &&Tag| {
        let about = ["src", "alt", "class", "id"].map(|name| tag.get(name).to_lowercase());
        tag.name == "img" && about.iter().any(|text| text.contains("logo"))
    };
    let logos = tags.iter().filter(is_logo).filter_map(|tag| {
        let url = link(tag, "src").filter(|url| url.scheme() != "data")?;
        let slot = super::import::slot_of(url.path().rsplit('/').next().unwrap_or_default());
        Some(Picture { url, slot })
    });
    let mut pictures: Vec<Picture> = Vec::new();
    for picture in mark.into_iter().chain(logos) {
        let is_new = !pictures
            .iter()
            .any(|known| known.slot == picture.slot || known.url == picture.url);
        if is_new && pictures.len() < MOST_PICTURES {
            pictures.push(picture);
        }
    }
    pictures
}

/// The first drawing with the word logo in it or right before it.
fn drawn_logo(page: &str) -> Option<String> {
    const BEFORE: usize = 240;
    let mut drawings = PATTERNS.drawing.find_iter(page);
    let drawing = drawings.find(|drawing| {
        let mut from = drawing.start().saturating_sub(BEFORE);
        while !page.is_char_boundary(from) {
            from += 1;
        }
        let head = drawing.as_str().split('>').next().unwrap_or_default();
        let before = &page[from..drawing.start()];
        (before.to_lowercase() + &head.to_lowercase()).contains("logo")
            && !drawing.as_str().contains("<use")
    })?;
    let text = drawing.as_str();
    Some(match text.contains("xmlns=") {
        true => text.to_string(),
        false => text.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1),
    })
}

fn channels(hex: &str) -> [f64; 3] {
    [1, 3, 5].map(|at| {
        let value = hex
            .get(at..at + 2)
            .and_then(|it| u8::from_str_radix(it, 16).ok());
        f64::from(value.unwrap_or_default()) / 255.0
    })
}

/// How far a colour is from grey, and how light it is.
fn look(hex: &str) -> (f64, f64) {
    let [r, g, b] = channels(hex);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    (most - least, 0.2126 * r + 0.7152 * g + 0.0722 * b)
}

/// The ground, the text and up to two accents: the colours that a page uses most.
pub fn colours(styles: &str, theme: Option<String>) -> Vec<BrandColour> {
    let mut counted: Vec<(String, usize)> = Vec::new();
    for found in PATTERNS.colour.find_iter(styles) {
        let Some(hex) = hex(found.as_str()) else {
            continue;
        };
        match counted.iter_mut().find(|(known, _)| *known == hex) {
            Some((_, count)) => *count += 1,
            None => counted.push((hex, 1)),
        }
    }
    counted.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let all = theme
        .into_iter()
        .chain(counted.into_iter().map(|(hex, _)| hex));
    let all: Vec<_> = all.collect();
    let first = |wanted: &dyn Fn(f64, f64) -> bool| {
        let mut all = all.iter();
        all.find(|hex| {
            let (chroma, light) = look(hex);
            wanted(chroma, light)
        })
    };
    let dark = first(&|chroma, light| chroma < 0.12 && light < 0.2);
    let light = first(&|chroma, light| chroma < 0.12 && light > 0.8);
    let accents = all.iter().filter(|hex| look(hex).0 > 0.3).take(2);
    let named = |hex: &String, role: &str| BrandColour {
        hex: hex.clone(),
        role: role.to_string(),
        name: None,
    };
    let grounds = dark.map(|hex| named(hex, "background"));
    let texts = light.map(|hex| named(hex, "text"));
    let accents = accents.map(|hex| named(hex, "accent"));
    grounds.into_iter().chain(texts).chain(accents).collect()
}

fn families(styles: &str) -> Vec<String> {
    let mut families: Vec<String> = Vec::new();
    for found in PATTERNS.family.captures_iter(styles) {
        let family = found[1].trim().to_string();
        let is_plain = NO_FAMILIES.contains(&&*family.to_lowercase());
        let is_icon = family.to_lowercase().contains("icon") || family.starts_with("__");
        if !is_plain && !is_icon && !families.contains(&family) && families.len() < MOST_FONTS {
            families.push(family);
        }
    }
    families
}

async fn text_of(response: Response) -> Option<String> {
    let bytes = read_text(response, LARGEST_PAGE).await.ok()??;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

async fn styles(web: &Web, tags: &[Tag], page: &Url) -> (String, Vec<Face>) {
    let sheets = tags
        .iter()
        .filter(|tag| tag.name == "link" && tag.get("rel") == "stylesheet");
    let sheets = sheets.filter_map(|tag| page.join(tag.get("href")).ok());
    let (mut styles, mut declared) = (String::new(), Vec::new());
    for sheet in sheets.take(MOST_SHEETS) {
        if let Ok((response, sheet)) = follow(web, sheet.as_str()).await
            && response.status() == 200
            && let Some(text) = text_of(response).await
        {
            declared.extend(faces(&text, &sheet));
            styles.push_str(&text);
        }
    }
    (styles, declared)
}

async fn picture(
    into: &KitAt<'_>,
    web: &Web,
    picture: &Picture,
    folder: &std::path::Path,
) -> Result<uncut_protocol::BrandFile, String> {
    let (response, url) = follow(web, picture.url.as_str()).await?;
    let ending = ending_of(&content_type(&response), &url);
    let ending = ending.filter(|ending| is_logo(&format!("a.{ending}")));
    let ending = ending.ok_or("it isn't a picture")?;
    if response.status() != 200 {
        return Err("it isn't there".into());
    }
    let (part, _) = write(response, folder, LARGEST_PICTURE).await?;
    let slot = match picture.slot {
        LogoSlot::Mark => "mark",
        LogoSlot::Dark => "logo-dark",
        LogoSlot::Light => "logo",
    };
    let file = folder.join(format!("{}-{slot}.{ending}", site_name(&url)));
    part.persist(&file)
        .map_err(|error| trouble::reason(&error.error))?;
    into.add(&file)
}

fn site_name(url: &Url) -> String {
    let host = host_of(url);
    let host = host.strip_prefix("www.").unwrap_or(&host);
    safe_name(host.split([':', '.']).next().unwrap_or("site"))
}

pub async fn read(
    into: &KitAt<'_>,
    web: &Web,
    response: Response,
    url: Url,
) -> Result<Imported, String> {
    let host = host_of(&url);
    let page = text_of(response).await;
    let page = page.ok_or_else(|| format!("{host} sent a page that couldn't be read."))?;
    let tags = tags(&page);
    let folder = tempfile::tempdir().map_err(|error| trouble::sentence(&error))?;
    let mut files = Vec::new();
    if let Some(drawing) = drawn_logo(&page) {
        let file = folder.path().join(format!("{}-logo.svg", site_name(&url)));
        let written = fs::write(&file, drawing).map_err(|error| trouble::reason(&error));
        files.extend(written.and_then(|()| into.add(&file)).ok());
    }
    for found in pictures(&tags, &url) {
        let has_slot = files
            .iter()
            .any(|file: &uncut_protocol::BrandFile| file.slot == Some(found.slot));
        if has_slot {
            continue;
        }
        match picture(into, web, &found, folder.path()).await {
            Ok(file) => files.push(file),
            Err(problem) => tracing::debug!("a picture of {host} was left out: {problem}"),
        }
    }
    let inline = PATTERNS.style.captures_iter(&page);
    let mut looks: String = inline.map(|style| style[1].to_string()).collect();
    let mut declared = faces(&looks, &url);
    let (linked, others) = styles(web, &tags, &url).await;
    looks.push_str(&linked);
    declared.extend(others);
    let families = families(&looks);
    files.extend(bring(into, web, &families, &declared, folder.path()).await);
    let meta = |names: &[&str]| {
        let mut found = tags
            .iter()
            .filter(|tag| tag.name == "meta")
            .filter(|tag| names.contains(&tag.get("name")) || names.contains(&tag.get("property")));
        found.find_map(|tag| Some(tag.get("content")).filter(|text| !text.is_empty()))
    };
    let about = meta(&["description", "og:description"]).map(str::to_string);
    let theme = meta(&["theme-color"]).and_then(hex);
    let page = BrandPage {
        url: url.to_string(),
        about,
        colors: colours(&looks, theme),
        fonts: families,
    };
    if files.is_empty() && page.colors.is_empty() && page.fonts.is_empty() {
        return Err(format!(
            "{host} shows no logo, colours or fonts that Uncut could read. Give a file's own address, or choose files."
        ));
    }
    Ok(Imported {
        files,
        page: Some(page),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r##"<head><link rel="shortcut icon" href="/favicon.ico">
<link rel='icon' type='image/svg+xml' href='/icon.svg'>
<meta name="description" content="Tools &amp; toys"></head>
<header><a class="Logo"><svg viewBox="0 0 1 1"><path d="M0 0"/></svg></a>
<img src="/img/hero.png"><img alt="Acme logo" src="/img/acme-white.png"></header>"##;

    #[test]
    fn a_page_gives_its_mark_and_its_logos() {
        let url = Url::parse("https://www.acme.dev/home").unwrap();
        let found = pictures(&tags(PAGE), &url);
        let found: Vec<_> = found.iter().map(|it| (it.url.path(), it.slot)).collect();
        assert_eq!(
            found,
            [
                ("/icon.svg", LogoSlot::Mark),
                ("/img/acme-white.png", LogoSlot::Dark)
            ]
        );
        assert!(drawn_logo(PAGE).unwrap().contains("xmlns="));
        assert_eq!(site_name(&url), "acme");
    }

    #[test]
    fn the_most_used_colours_get_their_roles() {
        let styles = "a{color:#fff;background:#0B0B0B}b{color:#ffffff;border:#ff5500}c{color:#f50;font-family:'Space Grotesk',sans-serif}d{font-family:inherit}";
        let found = colours(styles, None);
        let found: Vec<_> = found.iter().map(|it| (&*it.hex, &*it.role)).collect();
        assert_eq!(
            found,
            [
                ("#0b0b0b", "background"),
                ("#ffffff", "text"),
                ("#ff5500", "accent")
            ]
        );
        assert_eq!(families(styles), ["Space Grotesk"]);
    }
}
