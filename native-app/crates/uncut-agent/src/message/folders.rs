//! What is in a folder the user named, for the message and the chat.

use std::cmp::Ordering;
use std::fs;
use std::path::Path;

use crate::permissions::{NamedFolder, shown};
use uncut_protocol::agent::ListedFolder;

const MOST_NAMES: usize = 40;

pub const VIDEOS: [&str; 12] = [
    "mp4", "mov", "m4v", "mkv", "webm", "avi", "mts", "m2ts", "mxf", "3gp", "insv", "lrv",
];
pub const SOUNDS: [&str; 10] = [
    "wav", "mp3", "m4a", "aac", "aif", "aiff", "flac", "ogg", "opus", "caf",
];
pub const IMAGES: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "svg",
];

/// Without what is hidden or deeper.
struct Listing {
    files: Vec<String>,
    folders: Vec<String>,
}

/// The folders named in a message, each with a line about what is in it.
pub fn block(named: &[NamedFolder], project: &str, home: &str) -> (Vec<ListedFolder>, String) {
    let described = named.iter().map(|folder| describe(folder, project, home));
    let (listed, lines): (Vec<_>, Vec<_>) = described.unzip();
    if lines.is_empty() {
        return (listed, String::new());
    }
    let lines = lines.join("\n");
    let block = format!(
        "<folders>\nThe folders the user named in this message, each listed by Uncut (top level, hidden files left out). Use every one of them; media_import takes these paths.\n{lines}\n</folders>"
    );
    (listed, block)
}

fn describe(folder: &NamedFolder, project: &str, home: &str) -> (ListedFolder, String) {
    let path = shown(&folder.folder, project, home);
    let refused = |problem: &str| ListedFolder {
        path: path.clone(),
        files: 0,
        folders: 0,
        problem: Some(problem.to_string()),
    };
    if let Some(problem) = &folder.problem {
        let line = format!(
            "{path}: not listed, {problem}. Ask the user for the folder inside it they mean, or use the files they named by their full paths."
        );
        return (refused(problem), line);
    }
    let Some(listing) = list(Path::new(&folder.folder)) else {
        let line = format!(
            "{path}: Uncut can't read it (macOS may need Files and Folders access for Uncut)."
        );
        return (refused("Uncut can't read it"), line);
    };
    let count = listing.files.len() + listing.folders.len();
    let all = listing.files.iter().chain(&listing.folders);
    let names: Vec<_> = all.take(MOST_NAMES).map(String::as_str).collect();
    let what = match (names.len(), count - names.len()) {
        (0, _) => ", empty".to_string(),
        (_, 0) => format!(": {}", names.join(", ")),
        (_, more) => format!(": {} and {more} more", names.join(", ")),
    };
    let line = format!("{path} ({}): {}{what}.", folder.folder, in_words(&listing));
    let listed = ListedFolder {
        path,
        files: listing.files.len(),
        folders: listing.folders.len(),
        problem: None,
    };
    (listed, line)
}

fn list(folder: &Path) -> Option<Listing> {
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            folders.push(name + "/");
        } else if kind.is_file() || kind.is_symlink() {
            files.push(name);
        }
    }
    files.sort_by(|a, b| by_name(a, b));
    folders.sort_by(|a, b| by_name(a, b));
    Some(Listing { files, folders })
}

/// As people sort: "clip 2" comes before "Clip 10".
pub fn by_name(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let order = match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (x, y) = (digits(&mut a), digits(&mut b));
                x.len().cmp(&y.len()).then(x.cmp(&y))
            }
            (Some(x), Some(y)) => {
                a.next();
                b.next();
                let is_word = |character: char| character.is_alphanumeric();
                is_word(x)
                    .cmp(&is_word(y))
                    .then_with(|| x.to_lowercase().cmp(y.to_lowercase()))
            }
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// The digits that come next, without zeros before them.
fn digits(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut found = String::new();
    while let Some(digit) = characters.next_if(char::is_ascii_digit) {
        found.push(digit);
    }
    found.trim_start_matches('0').to_string()
}

/// "12 files (3 videos, 8 images) and 2 folders"
fn in_words(listing: &Listing) -> String {
    let count_of = |kinds: &[&str]| {
        let is_one = |name: &&String| {
            let extension = Path::new(name)
                .extension()
                .and_then(|extension| extension.to_str());
            extension.is_some_and(|it| kinds.contains(&it.to_lowercase().as_str()))
        };
        listing.files.iter().filter(is_one).count()
    };
    let kinds = [
        (count_of(&VIDEOS), "video"),
        (count_of(&IMAGES), "image"),
        (count_of(&SOUNDS), "sound"),
    ];
    let kinds = kinds.iter().filter(|(count, _)| *count > 0);
    let kinds: Vec<_> = kinds.map(|(count, one)| counted(*count, one)).collect();
    let kinds = match kinds.is_empty() {
        true => String::new(),
        false => format!(" ({})", kinds.join(", ")),
    };
    let folders = match listing.folders.len() {
        0 => String::new(),
        count => format!(" and {}", counted(count, "folder")),
    };
    format!("{}{kinds}{folders}", counted(listing.files.len(), "file"))
}

fn counted(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_numbers_sort_as_people_expect() {
        let mut names = ["clip 10.mov", "Clip 2.mov", "b.mov", "a.mov"];
        names.sort_by(|a, b| by_name(a, b));
        assert_eq!(names, ["a.mov", "b.mov", "Clip 2.mov", "clip 10.mov"]);
    }
}
