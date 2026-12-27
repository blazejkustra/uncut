//! Font files as they lie on the disk: TrueType, OpenType, and the packed WOFF and WOFF2 of the
//! web. Whoever reads one gets it unpacked.

use std::path::Path;
use std::{fs, io};

use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider as _};
use thiserror::Error;

use super::fonts::families_of;

pub const FONT_ENDINGS: [&str; 4] = ["ttf", "otf", "woff", "woff2"];
const MB: usize = 1024 * 1024;
const MOST_UNPACKED: usize = 64 * MB;
/// Where both kinds of WOFF say how large the font is.
const SIZE_AT: usize = 16;
const LONGEST_FAMILY: usize = 80;

#[derive(Debug, Error)]
pub enum FontProblem {
    #[error("the font file couldn't be read: {0}")]
    Unreadable(#[from] io::Error),
    #[error("the font is over {} MB when it is unpacked", MOST_UNPACKED / MB)]
    Huge,
    #[error("the font file is damaged")]
    Damaged,
    #[error(
        "the font file has no name to use it by (letters, digits, spaces, _ . -; up to {LONGEST_FAMILY})"
    )]
    Nameless,
}

pub fn is_font_file(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    FONT_ENDINGS.iter().any(|known| ending == *known)
}

pub fn read_font(file: &Path) -> Result<Vec<u8>, FontProblem> {
    unpacked(fs::read(file)?)
}

fn unpacked(font: Vec<u8>) -> Result<Vec<u8>, FontProblem> {
    let unpack = match font.get(..4) {
        Some(b"wOF2") => wuff::decompress_woff2,
        Some(b"wOFF") => wuff::decompress_woff1,
        _ => return Ok(font),
    };
    let size = font.get(SIZE_AT..).and_then(<[u8]>::first_chunk);
    let size = u32::from_be_bytes(*size.ok_or(FontProblem::Damaged)?);
    if size as usize > MOST_UNPACKED {
        return Err(FontProblem::Huge);
    }
    unpack(&font).map_err(|_| FontProblem::Damaged)
}

/// The family that a text finds a font file by when the file is called `name`: the one it names
/// itself, or the one in its name, since fonts of the web are often stripped of theirs.
pub fn family_in(file: &Path, name: &str) -> Result<String, FontProblem> {
    let font = read_font(file)?;
    let own = families_of(font.clone(), None).into_iter().next();
    let own = own.map(|family| family.trim().to_owned());
    if let Some(own) = own.filter(|family| is_family(family)) {
        return Ok(own);
    }
    let named = family_by_name(Path::new(name)).ok_or(FontProblem::Nameless)?;
    let is_font = !families_of(font, Some(&named)).is_empty();
    is_font.then_some(named).ok_or(FontProblem::Damaged)
}

/// Whether macOS can list the font. It ends the program over one that lacks these names.
pub fn has_names(font: &[u8]) -> bool {
    let Ok(font) = FontRef::new(font) else {
        return false;
    };
    let is_given = |id| font.localized_strings(id).next().is_some();
    is_given(StringId::FAMILY_NAME) && is_given(StringId::POSTSCRIPT_NAME)
}

pub fn is_family(name: &str) -> bool {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || " _.-".contains(letter);
    let starts_well = name.starts_with(|first: char| first.is_ascii_alphanumeric());
    starts_well && name.len() <= LONGEST_FAMILY && name.chars().all(is_plain)
}

/// "Geist" of `Geist-Bold.woff2`.
pub(super) fn family_by_name(file: &Path) -> Option<String> {
    let stem = file.file_stem()?.to_str()?;
    let family = stem.split('-').next()?.replace('_', " ");
    let family = family.trim();
    is_family(family).then(|| family.to_owned())
}
