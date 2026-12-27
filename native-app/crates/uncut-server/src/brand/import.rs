//! Logos and fonts for a kit out of a file, a folder or the web.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::collation::compare;
use uncut_protocol::{BrandFile, BrandFileKind, BrandPage, BrandScope, LogoSlot};
use uncut_scene::families_of;

use super::shape::{is_font, is_logo};
use super::shelf::Shelf;
use super::site;
use crate::agents::download::{
    cut, ending_of, follow, host_of, name_in, safe_name, write, wrong_bytes,
};
use crate::sounds::web::{Web, content_type};

const MOST_IN_FOLDER: usize = 24;
const LARGEST_DRAWN: u64 = 1024 * 1024;
const LARGEST_DOWNLOAD: u64 = 50 * 1024 * 1024;

static MARK: LazyLock<Regex> = LazyLock::new(|| {
    word("mark|logomark|icon|symbol|glyph|favicon|avatar|monogram|apple-touch-icon")
});
static DARK: LazyLock<Regex> = LazyLock::new(|| {
    word("dark|white|inverse|inverted|negative|reversed|knockout|on-?dark|for-?dark")
});

fn word(words: &str) -> Regex {
    Regex::new(&format!("(?i)(?:^|[^a-z])(?:{words})(?:[^a-z]|$)")).expect("a valid pattern")
}

#[derive(Default)]
pub struct Imported {
    pub files: Vec<BrandFile>,
    pub page: Option<BrandPage>,
}

/// The slot that a logo's name suggests.
pub fn slot_of(name: &str) -> LogoSlot {
    let stem = Path::new(name).file_stem().unwrap_or_default();
    let stem = stem.to_string_lossy();
    if MARK.is_match(&stem) {
        LogoSlot::Mark
    } else if DARK.is_match(&stem) {
        LogoSlot::Dark
    } else {
        LogoSlot::Light
    }
}

pub struct KitAt<'a> {
    pub shelf: &'a Shelf,
    pub kit: &'a str,
    pub scope: BrandScope,
}

impl KitAt<'_> {
    pub fn add(&self, file: &Path) -> Result<BrandFile, String> {
        let shown = file.file_name().unwrap_or_default().to_string_lossy();
        let ending = super::shape::ending_of(&shown);
        let checked = if ending == "jpeg" { "jpg" } else { &*ending };
        if (is_logo(&shown) || is_font(&shown))
            && let Some(problem) = wrong_bytes(file, checked)
        {
            return Err(format!("{shown}: {problem}"));
        }
        let family = is_font(&shown).then(|| family_in(file)).flatten();
        let name = self.shelf.add_file(self.kit, self.scope, file)?;
        Ok(match is_font(&name) {
            true => BrandFile {
                kind: BrandFileKind::Font,
                slot: None,
                family,
                name,
            },
            false => BrandFile {
                kind: BrandFileKind::Logo,
                slot: Some(slot_of(&name)),
                family: None,
                name,
            },
        })
    }

    pub fn take_from_disk(&self, path: &Path) -> Result<Vec<BrandFile>, String> {
        let shown = path.display();
        let about = fs::metadata(path).map_err(|_| format!("There's nothing at {shown}."))?;
        if about.is_file() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let ending = super::shape::ending_of(&name);
            let is_web_font = ["woff", "woff2"].contains(&&*ending);
            if !is_logo(&name) && !is_font(&name) && !is_web_font {
                return Err(format!(
                    "{name} isn't a logo picture (SVG, PNG, JPEG, WebP, GIF) or a font file (TTF, OTF)."
                ));
            }
            return Ok(vec![self.add(path)?]);
        }
        let files = logos_and_fonts_in(path);
        if files.is_empty() {
            return Err(format!(
                "{shown} has no logo pictures or font files (TTF, OTF)."
            ));
        }
        let files = files.iter().take(MOST_IN_FOLDER);
        files.map(|file| self.add(file)).collect()
    }

    pub async fn take_from_web(&self, web: &Web, address: &str) -> Result<Imported, String> {
        let (response, url) = follow(web, address).await?;
        let host = host_of(&url);
        let status = response.status().as_u16();
        if status != 200 {
            let path = cut(url.path(), 120);
            return Err(format!("{host} answered {status} for {path}."));
        }
        let kind = content_type(&response);
        if kind == "text/html" || kind == "application/xhtml+xml" {
            return site::read(self, web, response, url).await;
        }
        let not_a_file =
            || format!("{host} sent {kind}. Give the address of a page, a picture or a font.");
        let ending = ending_of(&kind, &url).ok_or_else(not_a_file)?;
        let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
        let failed = |problem| format!("Couldn't download it from {host}: {problem}");
        let (part, _) = write(response, folder.path(), LARGEST_DOWNLOAD)
            .await
            .map_err(failed)?;
        let file = folder
            .path()
            .join(format!("{}.{ending}", safe_name(&name_in(&url))));
        part.persist(&file).map_err(|error| error.to_string())?;
        Ok(Imported {
            files: vec![self.take_from_disk(&file)?.remove(0)],
            page: None,
        })
    }
}

fn family_in(font: &Path) -> Option<String> {
    let family = families_of(fs::read(font).ok()?).into_iter().next()?;
    Some(family.trim().to_string())
}

/// The colours that drawn logos are filled with.
pub fn colours_of(path: &Path) -> Option<BrandPage> {
    let files = match path.is_dir() {
        true => logos_and_fonts_in(path),
        false => vec![path.to_path_buf()],
    };
    let drawn = files.iter().filter(|file| {
        let is_drawn = file.extension().is_some_and(|ending| ending == "svg");
        is_drawn && fs::metadata(file).is_ok_and(|about| about.len() < LARGEST_DRAWN)
    });
    let drawn = drawn.take(MOST_IN_FOLDER);
    let drawn: Vec<_> = drawn
        .filter_map(|file| fs::read_to_string(file).ok())
        .collect();
    let colors = site::colours(&drawn.join("\n"), None);
    let page = |colors| BrandPage {
        url: String::new(),
        about: None,
        colors,
        fonts: Vec::new(),
    };
    (!colors.is_empty()).then(|| page(colors))
}

/// Not those of folders within, and none that is hidden.
fn logos_and_fonts_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.filter(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_shown = !name.starts_with('.') && entry.path().is_file();
        is_shown && (is_logo(&name) || is_font(&name))
    });
    let mut files: Vec<_> = files.map(|entry| entry.path()).collect();
    files.sort_by(|a, b| compare(&a.to_string_lossy(), &b.to_string_lossy()));
    files
}
