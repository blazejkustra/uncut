//! The files of `graphics/`: written once and never over one another, because earlier revisions of
//! the project still use them.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uncut_compat::text::trim;
use uncut_store::{LeadsOut, new_file_in_project};

use super::Arguments;
use super::arguments::{given, text};
use crate::js::patterns;

pub(super) const LARGEST: usize = 256 * 1024;
const MOST_EDITS: usize = 64;
const LAST_REVISION: usize = 1000;
const OUTSIDE: &str = "That graphic is outside the project's graphics folder.";
const FOLDER_OUTSIDE: &str =
    "The project's graphics folder points outside the project, so nothing was written.";
const NO_NAME: &str = "name must be a plain file name ending in .js, e.g. counter.js (letters, digits, dots, dashes, underscores).";
const NO_SCRIPT: &str = "script must be the graphic's scene script: import from \"uncut\" and export default function render(t, info).";
const NO_FROM: &str =
    "from must be an existing graphic's file name, e.g. film.js (or graphics/film.js).";
const OLD_KIND: &str = "from is an HTML graphic, which this version of Uncut can't draw or edit. Write it again as a scene script (docs_read graphics) under a new name.";

patterns! {
    NAME = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.js$";
    REVISION = r"-\d+$";
}

/// What the call asks to be written.
pub(super) struct Asked {
    pub name: String,
    pub script: String,
    /// The graphic that it is a new revision of.
    pub from: Option<String>,
}

/// A file that was just written. It goes again unless it is kept.
pub(super) struct Written {
    pub name: String,
    file: PathBuf,
    is_kept: bool,
}

impl Written {
    pub fn keep(mut self) {
        self.is_kept = true;
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        if !self.is_kept {
            let _ = fs::remove_file(&self.file);
        }
    }
}

pub(super) fn read(arguments: &Arguments, project: &Path) -> Result<Asked, String> {
    let name = given(arguments, "name");
    let is_new = given(arguments, "from").is_none() && given(arguments, "edits").is_none();
    let asked = match is_new {
        true => Asked {
            name: name.and_then(Value::as_str).ok_or(NO_NAME)?.to_string(),
            script: text(arguments, "script").unwrap_or_default().to_string(),
            from: None,
        },
        false => revision(arguments, project, name)?,
    };
    if !NAME.is_match(&asked.name) {
        return Err(NO_NAME.into());
    }
    if trim(&asked.script).is_empty() {
        return Err(NO_SCRIPT.into());
    }
    if asked.script.len() > LARGEST {
        return Err(format!(
            "The script is over {} KB; keep a graphic small (pictures and paths with much data belong in files of their own).",
            LARGEST / 1024
        ));
    }
    Ok(asked)
}

fn revision(arguments: &Arguments, project: &Path, name: Option<&Value>) -> Result<Asked, String> {
    let from = text(arguments, "from").unwrap_or_default();
    let from = from.strip_prefix("graphics/").unwrap_or(from);
    if from.ends_with(".html") {
        return Err(OLD_KIND.into());
    }
    if !NAME.is_match(from) {
        return Err(NO_FROM.into());
    }
    if given(arguments, "script").is_some() {
        return Err(
            "Pass either script (a whole new graphic) or from with edits, not both.".into(),
        );
    }
    let edits = given(arguments, "edits").and_then(Value::as_array);
    let edits = edits.map(Vec::as_slice).unwrap_or_default();
    if edits.is_empty() || edits.len() > MOST_EDITS {
        return Err(format!(
            "edits is a list of 1 to {MOST_EDITS} {{ old, new }} replacements, each old copied exactly from the file."
        ));
    }
    let mut script = source_of(project, from)?;
    for (place, edit) in edits.iter().enumerate() {
        script = replaced(&script, edit, place, from)?;
    }
    let named = name.and_then(Value::as_str).filter(|name| !name.is_empty());
    let name = match named {
        Some(name) => name.to_string(),
        None => next_name(project, from).ok_or("No free revision name: pass name.")?,
    };
    Ok(Asked {
        name,
        script,
        from: Some(from.to_string()),
    })
}

fn source_of(project: &Path, name: &str) -> Result<String, String> {
    let missing = |_| format!("There's no graphics/{name} to edit.");
    let project = project.canonicalize().map_err(missing)?;
    let folder = project.join("graphics").canonicalize().map_err(missing)?;
    let file = folder.join(name).canonicalize().map_err(missing)?;
    if !is_in(&folder, &project) || !is_in(&file, &folder) {
        return Err(OUTSIDE.into());
    }
    let length = file.metadata().map_err(missing)?.len();
    if length > LARGEST as u64 {
        return Err(format!("graphics/{name} is over {} KB.", LARGEST / 1024));
    }
    fs::read_to_string(file).map_err(missing)
}

fn is_in(path: &Path, folder: &Path) -> bool {
    path != folder && path.starts_with(folder)
}

fn replaced(script: &str, edit: &Value, place: usize, from: &str) -> Result<String, String> {
    let old = edit["old"].as_str().filter(|old| !old.is_empty());
    let (old, new) = old.zip(edit["new"].as_str()).ok_or_else(|| {
        format!(
            "edits[{place}] must be {{ old, new }}: old a non-empty string copied from the file, new its replacement (\"\" deletes it)."
        )
    })?;
    let at = script.find(old).ok_or_else(|| {
        let after = match place {
            0 => "",
            _ => " (after the edits before it)",
        };
        format!(
            "edits[{place}].old isn't in graphics/{from}{after}: copy it exactly, whitespace included. Nothing was written."
        )
    })?;
    let next = at + script[at..].chars().next().map_or(1, char::len_utf8);
    if script[next..].contains(old) {
        return Err(format!(
            "edits[{place}].old occurs more than once in graphics/{from}: include more of the surrounding text so it's unique. Nothing was written."
        ));
    }
    let (before, after) = (&script[..at], &script[at + old.len()..]);
    Ok(format!("{before}{new}{after}"))
}

fn next_name(project: &Path, from: &str) -> Option<String> {
    let stem = from.strip_suffix(".js").unwrap_or(from);
    let stem = REVISION.replace(stem, "");
    let folder = project.join("graphics");
    let names = (2..LAST_REVISION).map(|number| format!("{stem}-{number}.js"));
    let mut free = names.filter(|name| folder.join(name).symlink_metadata().is_err());
    free.next()
}

pub(super) fn write(project: &Path, asked: &Asked) -> Result<Written, String> {
    let name = &asked.name;
    let place = format!("graphics/{name}");
    let written = new_file_in_project(project, &place, asked.script.as_bytes());
    let file = written.map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => already_there(name),
        _ if LeadsOut::is_why(&error) => FOLDER_OUTSIDE.into(),
        _ => format!("Couldn't write {place}: {error}"),
    })?;
    Ok(Written {
        name: name.clone(),
        file,
        is_kept: false,
    })
}

fn already_there(name: &str) -> String {
    let stem = name.strip_suffix(".js").unwrap_or(name);
    format!(
        "graphics/{name} already exists, and graphics are never overwritten (earlier revisions use them). Write the new version under another name, e.g. {stem}-2.js, and point the item's src at it."
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use serde_json::json;

    use super::*;

    fn asked(project: &Path, arguments: Value) -> Result<Asked, String> {
        read(arguments.as_object().unwrap(), project)
    }

    fn put(project: &Path, name: &str, script: &str) -> Result<(), String> {
        let asked = asked(project, json!({ "name": name, "script": script }))?;
        write(project, &asked).map(Written::keep)
    }

    #[test]
    fn a_graphic_is_written_once() {
        let project = tempfile::tempdir().unwrap();
        let project = project.path();
        put(project, "a.js", "one").unwrap();
        assert!(
            put(project, "a.js", "two")
                .unwrap_err()
                .contains("e.g. a-2.js")
        );
        let file = project.join("graphics/a.js");
        assert_eq!(fs::read_to_string(&file).unwrap(), "one");
        let other = asked(project, json!({ "name": "b.js", "script": "b" })).unwrap();
        drop(write(project, &other).unwrap());
        assert!(!project.join("graphics/b.js").exists());
    }

    #[test]
    fn names_stay_in_the_folder() {
        let project = tempfile::tempdir().unwrap();
        for name in ["../a.js", "a/b.js", ".a.js", "a.html", "", "/tmp/a.js"] {
            assert!(put(project.path(), name, "x").is_err(), "{name}");
        }
        assert!(put(project.path(), "a.js", " ").is_err());
        let large = "x".repeat(LARGEST + 1);
        assert!(
            put(project.path(), "a.js", &large)
                .unwrap_err()
                .contains("256 KB")
        );
    }

    #[test]
    fn links_out_of_the_project_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let (project, outside) = (root.path().join("p"), root.path().join("outside"));
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.js"), "secret").unwrap();
        symlink(&outside, project.join("graphics")).unwrap();
        assert_eq!(put(&project, "a.js", "x").unwrap_err(), FOLDER_OUTSIDE);
        assert!(!outside.join("a.js").exists());
        let edits = json!([{ "old": "secret", "new": "x" }]);
        let edit = json!({ "from": "secret.js", "edits": edits });
        assert_eq!(asked(&project, edit.clone()).err().unwrap(), OUTSIDE);
        fs::remove_file(project.join("graphics")).unwrap();
        fs::create_dir(project.join("graphics")).unwrap();
        symlink(
            outside.join("secret.js"),
            project.join("graphics/secret.js"),
        )
        .unwrap();
        assert_eq!(asked(&project, edit).err().unwrap(), OUTSIDE);
        symlink(outside.join("new.js"), project.join("graphics/new.js")).unwrap();
        assert!(put(&project, "new.js", "x").is_err());
        assert!(!outside.join("new.js").exists());
    }

    #[test]
    fn an_edit_makes_a_new_revision() {
        let project = tempfile::tempdir().unwrap();
        let project = project.path();
        put(project, "film-2.js", "a b a").unwrap();
        let edited = |edits: Value| {
            asked(
                project,
                json!({ "from": "graphics/film-2.js", "edits": edits }),
            )
        };
        let one = edited(json!([{ "old": "b", "new": "c" }, { "old": "a c", "new": "" }])).unwrap();
        assert_eq!(
            (one.name.as_str(), one.script.as_str()),
            ("film-3.js", " a")
        );
        let twice = edited(json!([{ "old": "a", "new": "c" }])).err().unwrap();
        assert!(twice.contains("more than once"));
        let gone = json!([{ "old": "b", "new": "c" }, { "old": "b", "new": "" }]);
        assert!(
            edited(gone)
                .err()
                .unwrap()
                .starts_with("edits[1].old isn't")
        );
        assert!(edited(json!([])).is_err() && edited(json!([{ "old": "" }])).is_err());
    }
}
