//! The files that a dropped or chosen folder stands for.

use std::fs;
use std::path::{Path, PathBuf};

use uncut_core::subtitles::SubtitleFormat;
use uncut_media::probe::is_media_path;

const DEEPEST: usize = 8;
const MOST_FILES: usize = 2000;
const PROJECT: &str = "uncut";

/// Each folder becomes the footage in it and in the folders below, by name. One without any stays,
/// so that the import can say so.
pub(super) fn opened(paths: Vec<String>) -> Vec<String> {
    let mut all = Vec::new();
    for path in paths {
        let mut inside = Vec::new();
        if Path::new(&path).is_dir() {
            collect(Path::new(&path), 0, &mut inside);
        }
        match inside.is_empty() {
            true => all.push(path),
            false => all.extend(inside),
        }
    }
    all
}

fn collect(folder: &Path, depth: usize, all: &mut Vec<String>) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let entries = entries.filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'));
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    paths.sort();
    let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| path.is_dir());
    let files = files.iter().filter_map(|path| path.to_str());
    let usable =
        |path: &&str| is_media_path(Path::new(path)) || SubtitleFormat::of_name(path).is_some();
    let room = MOST_FILES.saturating_sub(all.len());
    all.extend(files.filter(usable).take(room).map(str::to_owned));
    let is_film = |path: &PathBuf| path.extension().is_some_and(|it| it == PROJECT);
    let goes_in = |path: &&PathBuf| depth < DEEPEST && !path.is_symlink() && !is_film(path);
    for below in folders.iter().filter(goes_in) {
        collect(below, depth + 1, all);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_the_footage_in_it_without_what_isnt_footage() {
        let place = tempfile::tempdir().unwrap();
        let root = place.path().join("Trip");
        let files = [
            "b.mov",
            "a.mp4",
            "notes.pdf",
            ".hidden.mp4",
            "day two/c.wav",
            "day two/c.srt",
            "Cut.uncut/media/d.mp4",
        ];
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let empty = place.path().join("Empty");
        fs::create_dir(&empty).unwrap();
        let given = [&root, &empty].map(|path| path.to_str().unwrap().to_owned());
        let found = opened(given.into());
        let below = |path: &String| {
            let path = Path::new(path).strip_prefix(place.path()).unwrap();
            path.to_str().unwrap().to_owned()
        };
        assert_eq!(
            found.iter().map(below).collect::<Vec<_>>(),
            [
                "Trip/a.mp4",
                "Trip/b.mov",
                "Trip/day two/c.srt",
                "Trip/day two/c.wav",
                "Empty"
            ]
        );
    }
}
