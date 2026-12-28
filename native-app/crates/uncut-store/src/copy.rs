//! A project's folder copied next to it. Its conversation stays behind with `history.db` and
//! `agent/`; the brief, the storyboard, reviews and the brand come along as files.

use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::text::{first_units, utf16_len};
use uncut_model::file_text;

use crate::error::ProjectError;
use crate::handover::take_lock;
use crate::history::{AgentChange, AgentField, DEFAULT_AGENT_ID, History};
use crate::in_project::write_in_project;
use crate::open_project::OpenProject;
use crate::projects::{MAX_NAME_LENGTH, PROJECT_FILE, Projects, read_text, real_folder};

const LEFT_BEHIND: [&str; 10] = [
    PROJECT_FILE,
    "history.db",
    "history.db-wal",
    "history.db-shm",
    "agent",
    ".cache/open.lock",
    ".cache/open.wanted",
    ".cache/trash",
    ".cache/work",
    ".cache/match-first-clip",
];
const NAME_TRIES: usize = 100;

/// The shape a copy is made for.
#[derive(Clone, Debug)]
pub struct CopyFormat {
    /// "9:16" for example.
    pub label: String,
    pub width: f64,
    pub height: f64,
}

/// What of a project's name its copy keeps.
type BaseOf = fn(&str) -> &str;

struct Place {
    folder: PathBuf,
    name: String,
}

impl Projects {
    /// Copies the open project for another shape, and opens the copy.
    pub fn copy(
        &self,
        from: &OpenProject,
        format: &CopyFormat,
    ) -> Result<OpenProject, ProjectError> {
        let suffix = format!(" {}", in_a_name(&format.label));
        let place = self.copy_folder(
            from.folder(),
            from.text(),
            (without_shape, &suffix),
            |folder| {
                let mut change = AgentChange::new(DEFAULT_AGENT_ID);
                let note = copy_note(&from.project().name, format);
                change.fields = vec![(AgentField::PendingNote, Some(note))];
                History::open(folder)
                    .save_agent(&change)
                    .map_err(io::Error::other)
            },
        )?;
        let file = self.read(&place)?;
        let lock = take_lock(&place, self.gives_way())?;
        Ok(OpenProject::begin(self.clone(), place, file, lock, true))
    }

    /// Copies a project that needn't be open, and lists the copy among the recent ones.
    pub fn duplicate(&self, folder: &Path) -> Result<PathBuf, ProjectError> {
        let folder = real_folder(folder, "The project folder")?;
        self.read(&folder)?;
        let named = (str::trim as BaseOf, " copy");
        let copy = self.copy_folder(&folder, &read_text(&folder)?, named, |_| Ok(()))?;
        let name = self.read(&copy)?.project.name.clone();
        self.recents().touch(&copy, &name);
        Ok(copy)
    }

    fn copy_folder(
        &self,
        from: &Path,
        text: &str,
        (base_of, suffix): (BaseOf, &str),
        finish: impl FnOnce(&Path) -> io::Result<()>,
    ) -> Result<PathBuf, ProjectError> {
        let failed = |error| ProjectError::io(from, error);
        let project = json::parse(text).map_err(io::Error::other);
        let project = project.map_err(failed)?;
        let name = project["name"].as_str().unwrap_or_default();
        let place = reserve(from, base_of(name), suffix).map_err(failed)?;
        let made = moved_text(text, from, &place)
            .and_then(|text| {
                copy_files(from, &place.folder, Path::new(""))?;
                finish(&place.folder)?;
                write_in_project(&place.folder, PROJECT_FILE, &text)
            })
            .map_err(failed)
            .and_then(|()| self.read(&place.folder));
        match made {
            Ok(_) => Ok(place.folder),
            Err(error) => {
                let _ = fs::remove_dir_all(&place.folder);
                Err(error)
            }
        }
    }
}

fn in_a_name(label: &str) -> String {
    let parts = label.split(|character: char| !character.is_ascii_alphanumeric());
    let mut name = String::new();
    let mut parts = parts.peekable();
    let mut is_after_gap = false;
    while let Some(part) = parts.next() {
        if is_after_gap && (!part.is_empty() || parts.peek().is_none()) {
            name.push('x');
        }
        is_after_gap = true;
        name.push_str(part);
    }
    name
}

/// What a folder is named for a project of this name.
fn as_folder(name: &str) -> String {
    let is_refused = |letter: char| letter.is_control() || matches!(letter, '/' | '\\' | ':');
    let name = name.replace(is_refused, "-");
    let name = name.trim_matches(|letter: char| letter == '.' || letter.is_whitespace());
    name.to_owned()
}

/// "Moves" for "Moves 9x16" and "Moves 9x16 2".
fn without_shape(name: &str) -> &str {
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
    let is_shape = |text: &str| {
        let sides = text.split_once('x');
        sides.is_some_and(|(width, height)| is_number(width) && is_number(height))
    };
    let Some((before, last)) = name.rsplit_once(' ') else {
        return name;
    };
    if is_shape(last) {
        return without_shape(before);
    }
    match before.rsplit_once(' ') {
        Some((before, shape)) if is_number(last) && is_shape(shape) => without_shape(before),
        _ => name,
    }
}

/// Makes `<name><suffix>.uncut` beside the project, or `<name><suffix> 2.uncut` and so on.
fn reserve(from: &Path, name: &str, suffix: &str) -> io::Result<Place> {
    let parent = from.parent().unwrap_or(from);
    let own = from.file_name().unwrap_or_default().to_string_lossy();
    let own = own.strip_suffix(".uncut").unwrap_or(&own);
    let base = match as_folder(name) {
        name if name.is_empty() => own.to_owned(),
        name => name,
    };
    let room = MAX_NAME_LENGTH - utf16_len(suffix) - format!(" {NAME_TRIES}").len();
    let name = format!("{}{suffix}", first_units(&base, room).trim_end());
    for number in 1..=NAME_TRIES {
        let name = match number {
            1 => name.clone(),
            _ => format!("{name} {number}"),
        };
        let folder = parent.join(format!("{name}.uncut"));
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(Place { folder, name }),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    let parent = parent.display();
    Err(io::Error::other(format!(
        "There are already {NAME_TRIES} copies of {name} in {parent}"
    )))
}

/// Media kept by its absolute path inside the original points into the copy.
fn moved_text(text: &str, from: &Path, to: &Place) -> io::Result<String> {
    let moved = text.replace(&escaped(from), &escaped(&to.folder));
    let mut project = json::parse(&moved).map_err(io::Error::other)?;
    project["name"] = Value::String(to.name.clone());
    Ok(file_text(&project))
}

fn escaped(folder: &Path) -> String {
    let quoted = json::stringify(&Value::String(format!("{}/", folder.display())));
    quoted.trim_matches('"').to_string()
}

/// Clones where the disk can, which takes no more space, else copies.
fn copy_files(from: &Path, to: &Path, inside: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from.join(inside))? {
        let entry = entry?;
        let path = inside.join(entry.file_name());
        if LEFT_BEHIND.iter().any(|left| path == Path::new(left)) {
            continue;
        }
        let kind = entry.file_type()?;
        let target = to.join(&path);
        if kind.is_symlink() {
            let original = fs::read_link(entry.path())?;
            symlink(from.join(inside).join(original), target)?;
        } else if kind.is_dir() {
            fs::create_dir_all(target)?;
            copy_files(from, to, &path)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn copy_note(name: &str, format: &CopyFormat) -> String {
    let CopyFormat {
        label,
        width,
        height,
    } = format;
    format!(
        "This project is a copy of \"{name}\", made for a {label} version ({width}×{height}), and \
         this is a new chat. The timeline came over from the original; the brief, storyboard and \
         reviews here were written for the original's format."
    )
}

#[cfg(test)]
mod tests {
    use super::{in_a_name, without_shape};

    #[test]
    fn a_shape_fits_in_a_folder_name() {
        assert_eq!(in_a_name("9:16"), "9x16");
        assert_eq!(in_a_name("Story (9:16)"), "Storyx9x16x");
        assert_eq!(in_a_name("square"), "square");
    }

    #[test]
    fn a_new_shape_takes_the_place_of_the_old_one_in_a_name() {
        for name in ["Moves", "Moves 9x16", "Moves 9x16 2", "Moves 9x16 16x9 2"] {
            assert_eq!(without_shape(name), "Moves");
        }
        for name in ["Trip 2", "9x16", "Phoenix", "Day 4x", "Moves 9x16 copy"] {
            assert_eq!(without_shape(name), name);
        }
    }
}
