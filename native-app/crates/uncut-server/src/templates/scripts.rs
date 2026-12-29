//! The files that the graphics of a template are drawn from.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use uncut_compat::trouble;
use uncut_store::{folder_in_project, write_in_project};

use crate::whole_files::{copy_new, have_same_bytes};

pub const GRAPHICS: &str = "graphics";
const LARGEST_FILE: u64 = 40 * 1024 * 1024;
const MOST_FILES: usize = 200;

/// Files of a folder, as names from it. Links aren't followed.
fn files_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![PathBuf::new()];
    while let Some(inner) = open.pop() {
        let entries = fs::read_dir(folder.join(&inner)).into_iter().flatten();
        for entry in entries.flatten() {
            let name = inner.join(entry.file_name());
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => open.push(name),
                Ok(kind) if kind.is_file() => {
                    found.extend(name.to_str().map(str::to_string));
                }
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// The scripts and whatever they name: other scripts, pictures and models.
pub fn needed(folder: &Path, scripts: Vec<String>) -> Vec<String> {
    let all = files_in(folder);
    let mut needed = BTreeSet::new();
    let mut open = scripts;
    while let Some(name) = open.pop() {
        if !all.contains(&name) || !needed.insert(name.clone()) {
            continue;
        }
        let Ok(text) = fs::read_to_string(folder.join(&name)) else {
            continue;
        };
        let is_named = |file: &&String| {
            let last = Path::new(file.as_str()).file_name();
            let last = last.and_then(|last| last.to_str()).unwrap_or(file);
            text.contains(last)
        };
        open.extend(all.iter().filter(is_named).cloned());
    }
    needed.into_iter().take(MOST_FILES).collect()
}

pub fn copy_all(from: &Path, names: &[String], into: &Path) -> io::Result<()> {
    for name in names {
        let source = from.join(name);
        if source.symlink_metadata()?.len() > LARGEST_FILE {
            continue;
        }
        let target = into.join(name);
        let (Some(folder), Some(last)) = (target.parent(), target.file_name()) else {
            continue;
        };
        fs::create_dir_all(folder)?;
        copy_new(&source, folder, &last.to_string_lossy())?;
    }
    Ok(())
}

/// `charts/bar.js` as `charts/bar-weekly.js`.
pub fn renamed(name: &str, suffix: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, kind)) => format!("{stem}{suffix}.{kind}"),
        None => format!("{name}{suffix}"),
    }
}

fn last_of(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// A script with the names of the others as they are called now.
fn script_with(text: &str, names: &[String], suffix: &str) -> String {
    let mut lasts: Vec<_> = names.iter().map(|name| last_of(name)).collect();
    lasts.sort_by_key(|last| std::cmp::Reverse(last.len()));
    lasts.dedup();
    let rename = |text: String, last: &&str| text.replace(*last, &renamed(last, suffix));
    lasts.iter().fold(text.to_owned(), rename)
}

struct Brought<'a> {
    from: &'a Path,
    names: &'a [String],
    suffix: String,
}

impl Brought<'_> {
    fn script(&self, name: &str) -> Option<String> {
        let is_renamed = !self.suffix.is_empty() && name.ends_with(".js");
        let text = is_renamed.then(|| fs::read_to_string(self.from.join(name)).ok())??;
        Some(script_with(&text, self.names, &self.suffix))
    }

    fn fits(&self, graphics: &Path) -> bool {
        self.names.iter().all(|name| {
            let there = graphics.join(renamed(name, &self.suffix));
            let is_same = || match self.script(name) {
                Some(text) => fs::read_to_string(&there).is_ok_and(|other| other == text),
                None => have_same_bytes(&self.from.join(name), &there).unwrap_or(false),
            };
            there.symlink_metadata().is_err() || is_same()
        })
    }

    fn write(&self, project: &Path) -> io::Result<()> {
        for name in self.names {
            let target = Path::new(GRAPHICS).join(renamed(name, &self.suffix));
            if let Some(text) = self.script(name) {
                write_in_project(project, &target, &text)?;
                continue;
            }
            let folder = target.parent().unwrap_or(Path::new(GRAPHICS));
            let folder = folder_in_project(project, folder)?;
            let last = target.file_name().unwrap_or_default().to_string_lossy();
            copy_new(&self.from.join(name), &folder, &last)?;
        }
        Ok(())
    }
}

/// Copies the files of a template into the project's graphics. Returns what their names end in
/// there, which is nothing unless another file has one of the names.
pub fn bring(from: &Path, project: &Path, id: &str) -> Result<String, String> {
    let names = files_in(from);
    let numbered = (2..100).map(|number| format!("-{id}-{number}"));
    let suffixes = [String::new(), format!("-{id}")]
        .into_iter()
        .chain(numbered);
    let mut tries = suffixes.map(|suffix| Brought {
        from,
        names: &names,
        suffix,
    });
    let graphics = project.join(GRAPHICS);
    let brought = tries
        .find(|it| it.fits(&graphics))
        .ok_or("Remove some of the old copies of this template from the project first.")?;
    brought
        .write(project)
        .map_err(|error| trouble::sentence(&error))?;
    Ok(brought.suffix)
}
