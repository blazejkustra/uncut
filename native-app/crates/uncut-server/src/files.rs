//! One folder of this computer, for a window on another one. It only reads.

use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use uncut_compat::trouble;
use uncut_protocol::{EntryKind, FolderEntry, FolderListing, Refusal};

use crate::{paths, refusals};

const MOST_ENTRIES: usize = 2000;
const LONGEST_SHOWN: usize = 200;

pub(crate) fn list(asked: Option<&str>) -> Result<FolderListing, Refusal> {
    let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let asked = asked.map_or_else(|| home.clone(), PathBuf::from);
    let shown = asked.display().to_string();
    if !asked.is_absolute() || shown.contains('\0') {
        let shown: String = shown.chars().take(LONGEST_SHOWN).collect();
        let message = format!("Not an absolute path: {shown}");
        return Err(refusals::of_files("invalid-path", message));
    }
    let folder = paths::plain(&asked);
    let mut entries = entries_of(&folder).map_err(refused)?;
    entries.sort_by_cached_key(|entry| (entry.kind, entry.name.to_lowercase(), entry.name.clone()));
    entries.truncate(MOST_ENTRIES);
    Ok(FolderListing {
        dir: folder.display().to_string(),
        parent: folder.parent().map(|parent| parent.display().to_string()),
        home: home.display().to_string(),
        entries,
    })
}

fn entries_of(folder: &Path) -> io::Result<Vec<FolderEntry>> {
    let found = fs::read_dir(folder)?.flatten();
    Ok(found.filter_map(|entry| shown(&entry)).collect())
}

/// A link counts as what it leads to.
fn shown(entry: &DirEntry) -> Option<FolderEntry> {
    let name = entry.file_name().into_string().ok()?;
    if name.starts_with('.') {
        return None;
    }
    let path = entry.path();
    let found = fs::metadata(&path).ok()?;
    if found.is_dir() {
        let is_project = path.join("project.json").exists();
        return Some(FolderEntry {
            name,
            kind: EntryKind::Folder,
            size: None,
            project: is_project.then_some(true),
        });
    }
    found.is_file().then_some(FolderEntry {
        name,
        kind: EntryKind::File,
        size: Some(found.len()),
        project: None,
    })
}

fn refused(error: io::Error) -> Refusal {
    let (reason, message) = match error.kind() {
        ErrorKind::NotFound => ("missing", "That folder isn't there any more.".to_string()),
        ErrorKind::NotADirectory => ("not-a-folder", "That's a file, not a folder.".to_string()),
        ErrorKind::PermissionDenied => (
            "forbidden",
            "The server isn't allowed to read that folder.".to_string(),
        ),
        _ => (
            "io",
            format!("Couldn't read that folder: {}.", trouble::reason(&error)),
        ),
    };
    refusals::of_files(reason, message)
}
