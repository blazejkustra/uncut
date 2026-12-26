use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use uncut_compat::json;
use uncut_model::file_text;

use crate::atomic::write_atomic;
use crate::clock::iso_now;
use crate::file_lock::FileLock;

const KEPT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentProject {
    pub folder: PathBuf,
    pub name: String,
    pub opened_at: String,
}

/// The projects opened last, newest first, in a file that every running Uncut shares. It is a
/// convenience: a file that can't be read is an empty list, and one that can't be written stays.
#[derive(Clone, Debug)]
pub struct Recents {
    file: PathBuf,
}

impl Recents {
    pub fn in_folder(data_folder: &Path) -> Self {
        Self {
            file: data_folder.join("recents.json"),
        }
    }

    /// The ones that still have a project. The rest is forgotten.
    pub fn list(&self) -> Vec<RecentProject> {
        let _lock = FileLock::wait(&self.file);
        let entries = self.read();
        let count = entries.len();
        let kept: Vec<_> = entries
            .into_iter()
            .filter(|(_, recent)| recent.folder.join("project.json").exists())
            .collect();
        if kept.len() != count {
            self.write(kept.iter().map(|(entry, _)| entry.clone()).collect());
        }
        kept.into_iter().map(|(_, recent)| recent).collect()
    }

    /// Puts a project first, once however its folder was reached.
    pub fn touch(&self, folder: &Path, name: &str) {
        let _lock = FileLock::wait(&self.file);
        let folder = real(folder);
        let newest = json!({
            "dir": folder.to_string_lossy(),
            "name": name,
            "openedAt": iso_now(),
        });
        let others = self
            .read()
            .into_iter()
            .filter(|(_, recent)| real(&recent.folder) != folder)
            .map(|(entry, _)| entry);
        self.write([newest].into_iter().chain(others).take(KEPT).collect());
    }

    fn read(&self) -> Vec<(Value, RecentProject)> {
        let entries = fs::read_to_string(&self.file)
            .ok()
            .and_then(|text| json::parse(&text).ok());
        let Some(Value::Array(entries)) = entries else {
            return Vec::new();
        };
        entries
            .into_iter()
            .filter_map(|entry| {
                let recent = parse(&entry)?;
                Some((entry, recent))
            })
            .collect()
    }

    fn write(&self, entries: Vec<Value>) {
        if let Err(error) = self.try_write(entries) {
            tracing::warn!("can't save recents: {error}");
        }
    }

    fn try_write(&self, entries: Vec<Value>) -> io::Result<()> {
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        write_atomic(&self.file, &file_text(&Value::Array(entries)))
    }
}

fn parse(entry: &Value) -> Option<RecentProject> {
    Some(RecentProject {
        folder: entry["dir"].as_str()?.into(),
        name: entry["name"].as_str()?.to_string(),
        opened_at: entry["openedAt"].as_str()?.to_string(),
    })
}

fn real(folder: &Path) -> PathBuf {
    fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}
