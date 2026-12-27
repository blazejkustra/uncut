//! Where an export of the agent may go: a folder of the user's, never one that apps, the system or
//! Uncut keep to themselves.

use std::path::Path;

use uncut_compat::text::trim;

use crate::js::{pattern_in_any_case, patterns_in_any_case};
use crate::permissions::paths::{
    Disk, FileKind, RealDisk, expand_home, inside, named_folders, real,
};
use crate::posix;

/// What people call folders, and their names in the home folder.
const FOLDER_WORDS: [(&str, &str); 7] = [
    ("desktop", "Desktop"),
    ("downloads", "Downloads"),
    ("movies", "Movies"),
    ("documents", "Documents"),
    ("videos", "Movies"),
    ("music", "Music"),
    ("pictures", "Pictures"),
];
/// Leaves room for " 999.mp4" in the 255 bytes of a name.
const LONGEST_STEM: usize = 200;
const MOST_NUMBERED: usize = 999;

patterns_in_any_case! {
    VIDEO_ENDING = r"\.(?:mp4|mov)$";
    PATH_TO_VIDEO = r"^~?\/[^\n]*?\.(?:mp4|mov)\b";
    PATH_START = r#"(?:^|[\s"'`(<\[])~?\/"#;
    EXPORT = r"\bexport(?:ing)?\b";
    NOT_WISHED = r"(?:\b(?:not|never|dont|without|before)|n['’]t)(?:\s+[\w'’]+){0,2}\s+$";
    ONE_MADE = r"\b(?:the|last|previous|old|first|your|that|this)(?:\s+\w+)?\s+$";
}

pub(super) struct Ground<'a> {
    pub project: &'a str,
    pub data_folder: &'a str,
    pub home: &'a str,
}

/// The real path of the folder that was asked for, or of the usual one.
pub(super) fn folder(
    asked: Option<&str>,
    usual: &str,
    ground: &Ground<'_>,
) -> Result<String, String> {
    let home = ground.home;
    let said = trim(asked.unwrap_or_default()).trim_end_matches('/');
    let word = said.strip_prefix("~/").unwrap_or(said).to_lowercase();
    let word = FOLDER_WORDS.iter().find(|(name, _)| *name == word);
    let folder = match (said, word) {
        ("", _) => usual.to_string(),
        (_, Some((_, folder))) => posix::join(home, folder),
        ("~", _) => home.to_string(),
        (said, _) => expand_home(said, home),
    };
    if !folder.starts_with('/') {
        return Err(format!(
            "\"{said}\" isn't a folder Uncut knows: pass Desktop, Movies, Downloads or Documents, or a full path (/Users/you/… or ~/…)."
        ));
    }
    match RealDisk.kind(&folder) {
        Some(FileKind::Folder) => {}
        Some(FileKind::File) => return Err(format!("{folder} is a file, not a folder.")),
        None => {
            return Err(format!(
                "The folder {folder} doesn't exist. Make it first, or choose another."
            ));
        }
    }
    let at = |path: &str| real(path, "/", home, &RealDisk);
    let folder = at(&folder);
    match problem(
        &folder,
        &at(ground.project),
        &at(ground.data_folder),
        &at(home),
    ) {
        Some(problem) => Err(problem.to_string()),
        None => Ok(folder),
    }
}

fn problem(folder: &str, project: &str, data: &str, home: &str) -> Option<&'static str> {
    let low = |path: &str| path.to_lowercase();
    if inside(&low(folder), &low(data)) {
        return Some("That's Uncut's own data folder; choose another folder.");
    }
    if inside(&low(folder), &low(project)) {
        return Some(
            "That's inside the project (Finder shows it as one item, so the video would be hidden); choose another folder, like Desktop or Movies.",
        );
    }
    let is_hidden = |rest: &str| rest.split('/').any(|part| part.starts_with('.'));
    if inside(folder, home) {
        let rest = posix::below(folder, home).unwrap_or_default();
        if low(rest.split('/').next().unwrap_or_default()) == "library" {
            return Some("That's in ~/Library (apps' own files); choose another folder.");
        }
        return is_hidden(rest).then_some("That's a hidden folder; choose another folder.");
    }
    let disk = posix::below(folder, "/Volumes").filter(|rest| !rest.is_empty());
    if disk.is_some_and(|rest| !is_hidden(rest)) {
        return None;
    }
    Some("That's a system folder; choose a folder in your home folder or on an external disk.")
}

/// A name the Finder takes, with the ending of the codec.
pub(super) fn file_name(name: &str, ending: &str) -> String {
    let printable = name.chars().filter(|letter| !letter.is_ascii_control());
    let clean: String = printable
        .map(|letter| {
            if matches!(letter, '/' | ':' | '\\') {
                '-'
            } else {
                letter
            }
        })
        .collect();
    let clean = trim(trim(&clean).trim_start_matches('.'));
    let stem = trim(&VIDEO_ENDING.replace(clean, "")).to_string();
    let stem = if stem.is_empty() { "Untitled" } else { &stem };
    let dotted = format!(".{ending}");
    let has_ending = clean.to_lowercase().ends_with(&dotted);
    let ending = match has_ending {
        true => &clean[clean.len() - dotted.len()..],
        false => &dotted,
    };
    let longest = stem.floor_char_boundary(LONGEST_STEM);
    let stem = match stem.len() > LONGEST_STEM {
        true => trim(&stem[..longest]),
        false => stem,
    };
    format!("{stem}{ending}")
}

/// "cut.mp4", or "cut 2.mp4" when that is taken. A link that leads nowhere takes a name too.
pub(super) fn free_path(folder: &str, file: &str, in_use: &[String]) -> Option<String> {
    let (stem, ending) = file.rsplit_once('.')?;
    let mut paths = (1..=MOST_NUMBERED).map(|number| match number {
        1 => posix::join(folder, file),
        number => posix::join(folder, &format!("{stem} {number}.{ending}")),
    });
    paths.find(|path| {
        let is_there = Path::new(path).symlink_metadata().is_ok();
        !is_there && !in_use.contains(path)
    })
}

/// Whether the user writes that they want an export: "then export it", and neither "don't export
/// yet" nor "the last export".
pub(super) fn wants_export(message: &str) -> bool {
    let is_wish = |before: &str| !NOT_WISHED.is_match(before) && !ONE_MADE.is_match(before);
    let mut mentions = EXPORT.find_iter(message);
    mentions.any(|mention| is_wish(&message[..mention.start()]))
}

/// The folders of the videos whose paths the message has. The videos needn't be there yet.
fn folders_of_videos<'a>(message: &'a str, home: &'a str) -> impl Iterator<Item = String> + 'a {
    PATH_START.find_iter(message).filter_map(move |start| {
        let path = message[start.start()..].trim_start_matches(|letter| !"~/".contains(letter));
        let path = PATH_TO_VIDEO.find(path)?.as_str().replace("\\ ", " ");
        let path = expand_home(&path, home);
        Some(real(posix::dirname(&path), "/", home, &RealDisk))
    })
}

/// Whether the message says this folder: as a word after "to" or "in", with its path, or with the
/// path of a video in it.
pub(super) fn is_named_in(message: &str, folder: &str, project: &str, home: &str) -> bool {
    let is_said = |word: &str| {
        let place = format!(r"\b(?:to|in|into|on|onto)\s+(?:(?:my|the)\s+)?(?:~/)?{word}\b");
        pattern_in_any_case(&place).is_match(message)
    };
    let at = |path: &str| real(path, "/", home, &RealDisk);
    let mut words = FOLDER_WORDS.iter();
    if words.any(|(word, name)| at(&posix::join(home, name)) == folder && is_said(word)) {
        return true;
    }
    let named = named_folders(message, &at(project), home, &RealDisk);
    named.iter().any(|named| named.folder == folder)
        || folders_of_videos(message, home).any(|named| named == folder)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn exports_stay_out_of_folders_that_are_not_the_users() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().canonicalize().unwrap();
        for folder in [
            "Desktop",
            "Library/A",
            ".hidden",
            "a.uncut/media",
            "data",
            "Movies",
        ] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        symlink(home.join("Library"), home.join("Movies/link")).unwrap();
        fs::write(home.join("file"), "").unwrap();
        let home = home.to_string_lossy().into_owned();
        let (project, data) = (posix::join(&home, "a.uncut"), posix::join(&home, "data"));
        let ground = Ground {
            project: &project,
            data_folder: &data,
            home: &home,
        };
        let usual = posix::join(&home, "Movies");
        let of = |asked: &str| folder(Some(asked), &usual, &ground);
        let desktop = posix::join(&home, "Desktop");
        assert_eq!(folder(None, &usual, &ground).unwrap(), usual);
        assert_eq!(of("desktop").unwrap(), desktop);
        assert_eq!(of("~/Desktop/").unwrap(), desktop);
        for closed in [
            "~/Library/A",
            "~/.hidden",
            "~/a.uncut/media",
            "~/A.UNCUT",
            "~/data",
            "~/Movies/link",
            "/usr",
            "/Volumes",
            "~/gone",
            "~/file",
            "attic",
        ] {
            assert!(of(closed).is_err(), "{closed}");
        }
        assert!(is_named_in(
            "Export it to my Desktop please",
            &desktop,
            &project,
            &home
        ));
        assert!(is_named_in(
            &format!("put it in {desktop}/"),
            &desktop,
            &project,
            &home
        ));
        assert!(!is_named_in(
            "make a desktop app video",
            &desktop,
            &project,
            &home
        ));
    }

    #[test]
    fn a_video_to_come_names_its_folder() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().canonicalize().unwrap();
        fs::create_dir_all(home.join("films/old")).unwrap();
        let home = home.to_string_lossy().into_owned();
        let films = posix::join(&home, "films");
        let names = |message: &str| is_named_in(message, &films, "/p", &home);
        assert!(names(&format!("Export it to {films}/coast.mp4")));
        assert!(names(&format!(
            "Export it to \"{films}/Coast morning.mov\"."
        )));
        assert!(names(
            "Take /tmp/a.txt, then write ~/films/coast.mp4, please"
        ));
        for other in [
            format!("Export it to {films}/old/coast.mp4"),
            format!("Export it to {films}/new/coast.mp4"),
            format!("Export it to {films}2/coast.mp4"),
            "Export coast.mp4".to_string(),
        ] {
            assert!(!names(&other), "{other}");
        }
    }

    #[test]
    fn an_export_is_wanted_when_the_user_writes_so() {
        for wish in [
            "Export it",
            "Make a film of ten seconds, then export it",
            "Fix the title and export",
            "can you export this in 4K?",
        ] {
            assert!(wants_export(wish), "{wish}");
        }
        for other in [
            "Make a film",
            "Don't export it yet",
            "Don’t you export",
            "Trim it without exporting",
            "The last export was too long",
            "the exported file is dark",
        ] {
            assert!(!wants_export(other), "{other}");
        }
    }

    #[test]
    fn names_are_ones_the_finder_takes() {
        assert_eq!(file_name("a/b: c", "mp4"), "a-b- c.mp4");
        assert_eq!(file_name(" ..cut.MP4", "mp4"), "cut.MP4");
        assert_eq!(file_name("cut.mov", "mp4"), "cut.mp4");
        assert_eq!(file_name(".mp4", "mp4"), "mp4.mp4");
        assert_eq!(file_name("\u{7}", "mov"), "Untitled.mov");
        assert_eq!(file_name(&"ż".repeat(300), "mp4").len(), 204);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().to_string_lossy().into_owned();
        fs::write(root.path().join("a.mp4"), "").unwrap();
        symlink("/nowhere/at/all", root.path().join("a 2.mp4")).unwrap();
        let in_use = [posix::join(&folder, "a 3.mp4")];
        let free = free_path(&folder, "a.mp4", &in_use).unwrap();
        assert_eq!(posix::basename(&free), "a 4.mp4");
    }
}
