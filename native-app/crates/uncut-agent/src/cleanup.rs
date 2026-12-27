//! What the end of a turn takes away: graphics the agent wrote that nothing uses, which go to the
//! project's trash, and tracks it made that stayed empty.

use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};

use uncut_model::{Project, TrackRole};

use crate::js::patterns;
use crate::project_folder::{is_in_project, project_folder};

/// The states of this many revisions back still count as in use, so that undo finds its graphics.
pub const REVISIONS_IN_USE: i64 = 50;
const MOST_KEPT_READ: usize = 200;

patterns! {
    GRAPHIC = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.js$";
}

fn trash(turn_id: &str) -> String {
    format!(".cache/trash/{turn_id}/graphics")
}

/// Those of the agent's own graphics that no state and no other graphic names, in order.
pub fn unused_graphics(folder: &Path, written: &[String], states: &[String]) -> Vec<String> {
    let graphics = folder.join("graphics");
    let Ok(entries) = fs::read_dir(&graphics) else {
        return Vec::new();
    };
    let present = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned());
    let present: BTreeSet<_> = present.collect();
    let is_used = |name: &str| {
        let endings = ['"', '?', '#'].map(|end| format!("graphics/{name}{end}"));
        states
            .iter()
            .any(|state| endings.iter().any(|place| state.contains(place)))
    };
    let written: BTreeSet<_> = written
        .iter()
        .filter(|name| GRAPHIC.is_match(name))
        .collect();
    let unused: BTreeSet<_> = written
        .into_iter()
        .filter(|name| present.contains(*name) && !is_used(name))
        .collect();
    let kept = present
        .iter()
        .filter(|name| name.ends_with(".js") && !unused.contains(name));
    let kept = kept.take(MOST_KEPT_READ);
    let kept: Vec<_> = kept
        .filter_map(|name| fs::read_to_string(graphics.join(name)).ok())
        .collect();
    let is_named = |name: &str| kept.iter().any(|text| text.contains(name));
    unused
        .into_iter()
        .filter(|name| !is_named(name))
        .cloned()
        .collect()
}

/// The names that were moved.
pub fn to_trash(project: &Path, turn_id: &str, names: Vec<String>) -> io::Result<Vec<String>> {
    if names.is_empty() {
        return Ok(names);
    }
    let trash = project_folder(project, &trash(turn_id))?;
    let graphics = project_folder(project, "graphics")?;
    let move_one = |name: &String| fs::rename(graphics.join(name), trash.join(name)).is_ok();
    Ok(names.into_iter().filter(move_one).collect())
}

/// Puts graphics back, never over a file written since. The names that are back.
pub fn restore(project: &Path, turn_id: &str, names: &[String]) -> Vec<String> {
    let trash = project.join(trash(turn_id));
    let Ok(graphics) = project_folder(project, "graphics") else {
        return Vec::new();
    };
    if !is_in_project(project, &trash) {
        return Vec::new();
    }
    let names = names.iter().filter(|name| GRAPHIC.is_match(name));
    let back = names.filter(|name| {
        !graphics.join(name).exists() && fs::rename(trash.join(name), graphics.join(name)).is_ok()
    });
    back.cloned().collect()
}

/// Of the tracks the agent added. The main track and locked ones stay.
pub fn empty_tracks(project: &Project, added: &BTreeSet<String>) -> Vec<String> {
    let empty = project.tracks.iter().filter(|track| {
        added.contains(&track.id)
            && track.role != Some(TrackRole::Main)
            && track.locked != Some(true)
            && track.items.is_empty()
    });
    empty.map(|track| track.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("graphics")).unwrap();
        for (name, text) in files {
            fs::write(folder.path().join("graphics").join(name), text).unwrap();
        }
        folder
    }

    #[test]
    fn only_own_graphics_that_nothing_names_are_unused() {
        let files = [
            ("a.js", ""),
            ("b.js", ""),
            ("c.js", ""),
            ("users.js", "import \"./c.js\""),
        ];
        let project = project_with(&files);
        let written = ["a.js", "b.js", "c.js", "gone.js", "../b.js"].map(str::to_string);
        let states = [r#"{"src":"graphics/a.js"}"#.to_string()];
        assert_eq!(unused_graphics(project.path(), &written, &states), ["b.js"]);
    }

    #[test]
    fn graphics_come_back_but_never_over_a_new_file() {
        let project = project_with(&[("a.js", "old a"), ("b.js", "old b")]);
        let names = ["a.js", "b.js"].map(str::to_string);
        let moved = to_trash(project.path(), "turn-1", names.to_vec()).unwrap();
        assert_eq!(moved, names);
        let graphics = project.path().join("graphics");
        fs::write(graphics.join("b.js"), "new b").unwrap();
        assert_eq!(restore(project.path(), "turn-1", &moved), ["a.js"]);
        assert_eq!(fs::read_to_string(graphics.join("b.js")).unwrap(), "new b");
    }

    #[test]
    fn graphics_come_back_from_the_trash_of_the_project_only() {
        let folder = project_with(&[]);
        let project = folder.path().join("project");
        fs::create_dir_all(project.join(".cache/trash")).unwrap();
        fs::write(folder.path().join("graphics/a.js"), "of something else").unwrap();
        let names = ["a.js".to_string()];
        assert!(restore(&project, "../../..", &names).is_empty());
        assert!(folder.path().join("graphics/a.js").exists());
    }
}
