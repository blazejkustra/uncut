//! Which files a call of `media_import` means, and which it can't have.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde_json::{Value, json};
use uncut_compat::json::to_text;
use uncut_compat::text::trim;

use crate::message::folders::{IMAGES, SOUNDS, VIDEOS, by_name};
use crate::permissions::paths::{RealDisk, expand_home, inside, real, reference};
use crate::posix;

const MOST_FILES: usize = 50;
const MOST_SKIPPED: usize = 20;
const A_FOLDER: &str =
    "A folder: only the files directly inside the folder you named are imported.";
const NO_MEDIA: &str = "Not a media file (by its extension).";

/// Where the call comes from.
#[derive(Clone, Debug)]
pub(super) struct Place {
    pub project: String,
    pub home: String,
    pub data_folder: String,
    /// The chat read something of the web, so other projects are closed to it.
    pub is_only_here: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Planned {
    pub files: Vec<String>,
    /// What a folder has besides them, and why it stays.
    pub skipped: Vec<Skipped>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Skipped {
    pub path: String,
    pub reason: String,
    /// The media of the project it is already.
    pub media: Option<String>,
}

impl Skipped {
    pub fn new(path: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            reason: reason.into(),
            media: None,
        }
    }

    fn to_value(&self) -> Value {
        let mut shown = json!({ "path": self.path, "reason": self.reason });
        if let Some(media) = &self.media {
            shown["id"] = media.as_str().into();
        }
        shown
    }
}

impl Place {
    /// The path with links followed, also when there is nothing at their end.
    pub fn real(&self, path: &str) -> String {
        real(path, &self.project, &self.home, &RealDisk)
    }

    /// Whether a file lies outside of every project, where the rules for the agent's Read count.
    pub fn is_elsewhere(&self, path: &str) -> bool {
        let real = self.real(path);
        !inside(&real, &self.real(&self.project)) && !real.split('/').any(is_a_project)
    }

    fn problem(&self, real: &str, shown: &str) -> Option<String> {
        let project = self.real(&self.project);
        let cache = posix::join(&project, ".cache");
        if inside(real, &posix::join(&cache, "work")) {
            return None;
        }
        if inside(real, &cache) {
            return Some(format!(
                "{shown} is in the project's cache (.cache), which holds Uncut's own files, not footage. Files you made in .cache/work/ can be imported (they're copied into media/imports)."
            ));
        }
        if real == project {
            return Some(format!(
                "{shown} is the project's own folder. Import footage from the folder where it lives."
            ));
        }
        if inside(real, &project) && !inside(real, &posix::join(&project, "media")) {
            return Some(format!(
                "{shown} is inside the project's folder, which holds Uncut's own files. Import footage from the folder where it lives."
            ));
        }
        self.problem_of_other(real, &project, shown)
    }

    fn problem_of_other(&self, real: &str, project: &str, shown: &str) -> Option<String> {
        if inside(real, project) || !real.split('/').any(is_a_project) {
            return None;
        }
        if self.is_only_here {
            return Some(format!(
                "{shown} is in another project, and this chat has read web content: other projects are closed to it unless the user switches to Auto."
            ));
        }
        let data = self.real(&self.data_folder);
        let may_look = reference(real, project, &self.home, Some(&data)).is_some();
        (!may_look).then(|| {
            format!(
                "{shown} is one of another project's own files. Its media and graphics can be imported; media_search finds them."
            )
        })
    }
}

fn is_a_project(folder: &str) -> bool {
    folder.to_lowercase().ends_with(".uncut")
}

/// Refuses the whole call for a path that can't be meant. One that isn't there goes on: the import
/// says so for that file.
pub(super) fn plan(paths: &[Value], place: &Place) -> Result<Planned, String> {
    if paths.is_empty() {
        return Err("Pass path (a file or a folder) or paths.".into());
    }
    let mut planned = Planned::default();
    let mut seen = HashSet::new();
    for asked in paths {
        let named = asked.as_str().filter(|path| !trim(path).is_empty());
        let named = named.ok_or("Every path must be a non-empty string.")?;
        let path = expand_home(named, &place.home);
        if !path.starts_with('/') {
            return Err(format!(
                "\"{}\" isn't an absolute path. Pass the full path, like /Users/you/Movies/clip.mp4 (or ~/Movies/clip.mp4).",
                to_text(asked)
            ));
        }
        let real = place.real(&path);
        if let Some(problem) = place.problem(&real, &path) {
            return Err(problem);
        }
        let found = fs::metadata(&path);
        if let Err(error) = &found
            && error.kind() == ErrorKind::PermissionDenied
        {
            return Err(not_allowed(&path));
        }
        if found.is_ok_and(|found| found.is_dir()) {
            add_folder(&path, place, &mut seen, &mut planned)?;
        } else if seen.insert(real) {
            planned.files.push(path);
        }
    }
    if planned.files.len() > MOST_FILES {
        return Err(format!(
            "That's {} media files; media_import takes at most {MOST_FILES} per call. Import them in smaller groups (pass paths with up to {MOST_FILES} files).",
            planned.files.len()
        ));
    }
    Ok(planned)
}

fn add_folder(
    folder: &str,
    place: &Place,
    seen: &mut HashSet<String>,
    planned: &mut Planned,
) -> Result<(), String> {
    let entries = fs::read_dir(folder).map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => not_allowed(folder),
        ErrorKind::NotFound => format!("{folder} doesn't exist."),
        _ => format!("Couldn't read the folder {folder}: {error}"),
    })?;
    let names = entries.flatten().map(|entry| entry.file_name());
    let names = names.filter_map(|name| name.into_string().ok());
    let mut names: Vec<_> = names.filter(|name| !name.starts_with('.')).collect();
    names.sort_by(|a, b| by_name(a, b));
    for name in names {
        let file = posix::join(folder, &name);
        let Ok(found) = fs::metadata(&file) else {
            continue;
        };
        if found.is_dir() {
            planned.skipped.push(Skipped::new(file, A_FOLDER));
            continue;
        }
        if !found.is_file() {
            continue;
        }
        if !is_media(&name) {
            planned.skipped.push(Skipped::new(file, NO_MEDIA));
            continue;
        }
        let real = place.real(&file);
        if let Some(problem) = place.problem(&real, &file) {
            planned.skipped.push(Skipped::new(file, problem));
        } else if seen.insert(real) {
            planned.files.push(file);
        }
    }
    Ok(())
}

fn is_media(name: &str) -> bool {
    let ending = Path::new(name).extension().unwrap_or_default();
    let ending = ending.to_string_lossy().to_lowercase();
    let mut kinds = VIDEOS.iter().chain(&SOUNDS).chain(&IMAGES);
    kinds.any(|kind| *kind == ending)
}

fn not_allowed(path: &str) -> String {
    format!(
        "Uncut isn't allowed to read {path}. macOS asks for access to folders like Documents, Desktop and Downloads: allow Uncut in System Settings → Privacy & Security → Files and Folders (or Full Disk Access), then try again."
    )
}

/// The first of what was skipped, and how many there are of each reason when it is much.
pub(super) fn add_skipped(answer: &mut Value, skipped: &[Skipped]) {
    let shown = skipped.iter().take(MOST_SKIPPED).map(Skipped::to_value);
    answer["skipped"] = shown.collect();
    if skipped.len() <= MOST_SKIPPED {
        return;
    }
    answer["skippedTotal"] = skipped.len().into();
    let mut by_reason = json!({});
    for one in skipped {
        let count = by_reason[&one.reason].as_u64().unwrap_or_default();
        by_reason[&one.reason] = (count + 1).into();
    }
    answer["skippedByReason"] = by_reason;
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// Hidden places are refused, and other temporary folders are hidden.
    fn visible_folder() -> tempfile::TempDir {
        tempfile::Builder::new().prefix("tools").tempdir().unwrap()
    }

    struct Disk {
        root: tempfile::TempDir,
        place: Place,
    }

    fn disk() -> Disk {
        let root = visible_folder();
        let home = root.path().canonicalize().unwrap();
        for folder in [
            "a.uncut/media",
            "a.uncut/.cache/work",
            "b.uncut/media",
            "footage/deep",
        ] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        for file in [
            "a.uncut/project.json",
            "a.uncut/media/own.mp4",
            "a.uncut/.cache/frame.png",
            "a.uncut/.cache/work/made.png",
            "b.uncut/history.db",
            "b.uncut/media/its.mp4",
            "footage/clip 10.mp4",
            "footage/clip 2.MP4",
            "footage/notes.txt",
        ] {
            fs::write(home.join(file), file).unwrap();
        }
        let home = home.to_string_lossy().into_owned();
        Disk {
            root,
            place: Place {
                project: posix::join(&home, "a.uncut"),
                data_folder: posix::join(&home, "data"),
                home,
                is_only_here: false,
            },
        }
    }

    fn planned(place: &Place, path: &str) -> Result<Planned, String> {
        plan(&[path.into()], place)
    }

    #[test]
    fn a_folder_gives_its_own_media_files_in_order() {
        let disk = disk();
        let planned = planned(&disk.place, "~/footage").unwrap();
        let names: Vec<_> = planned.files.iter().map(|it| posix::basename(it)).collect();
        assert_eq!(names, ["clip 2.MP4", "clip 10.mp4"]);
        let reasons: Vec<_> = planned
            .skipped
            .iter()
            .map(|it| it.reason.as_str())
            .collect();
        assert_eq!(reasons, [A_FOLDER, NO_MEDIA]);
    }

    #[test]
    fn uncuts_own_files_stay_out_also_behind_links() {
        let disk = disk();
        let place = &disk.place;
        let home = &place.home;
        for own in [
            "a.uncut",
            "a.uncut/project.json",
            "a.uncut/.cache/frame.png",
        ] {
            assert!(planned(place, &posix::join(home, own)).is_err(), "{own}");
        }
        for good in ["a.uncut/media/own.mp4", "a.uncut/.cache/work/made.png"] {
            assert!(planned(place, &posix::join(home, good)).is_ok(), "{good}");
        }
        let link = disk.root.path().join("footage/link.mp4");
        symlink(posix::join(home, "b.uncut/history.db"), &link).unwrap();
        assert!(planned(place, "~/footage/link.mp4").is_err());
        let in_folder = planned(place, "~/footage").unwrap();
        assert_eq!(in_folder.files.len(), 2);
        let gone = disk.root.path().join("footage/gone.mp4");
        symlink(posix::join(home, "a.uncut/agent/gone.mp4"), &gone).unwrap();
        assert!(planned(place, "~/footage/gone.mp4").is_err());
    }

    #[test]
    fn media_of_other_projects_is_closed_after_web_content() {
        let disk = disk();
        let its = "~/b.uncut/media/its.mp4";
        assert!(planned(&disk.place, its).is_ok());
        assert!(planned(&disk.place, "~/b.uncut/history.db").is_err());
        let closed = Place {
            is_only_here: true,
            ..disk.place.clone()
        };
        assert!(planned(&closed, its).is_err());
        assert!(planned(&closed, "~/footage/clip 2.MP4").is_ok());
    }

    #[test]
    fn too_many_files_and_relative_paths_are_refused() {
        let disk = disk();
        for number in 0..51 {
            let file = disk.root.path().join(format!("footage/{number}.png"));
            fs::write(file, "").unwrap();
        }
        let refused = planned(&disk.place, "~/footage").unwrap_err();
        assert!(refused.starts_with("That's 53 media files"), "{refused}");
        assert!(planned(&disk.place, "footage/clip 2.MP4").is_err());
        assert!(plan(&[], &disk.place).is_err());
        assert!(plan(&[" ".into()], &disk.place).is_err());
    }
}
