//! The files of a plugin before and while they are copied.

use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::InstallError;

pub const MOST_BYTES: u64 = 50 * 1024 * 1024;
pub const MOST_FILES: usize = 5000;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub bytes: u64,
    pub files: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: MOST_BYTES,
            files: MOST_FILES,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    /// Below the plugin's folder.
    pub path: PathBuf,
    pub kind: EntryKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EntryKind {
    Folder { mode: u32 },
    File { mode: u32 },
    Link { to: PathBuf },
}

/// Lists what is to be copied. Links must be relative and stay inside, and nothing but files,
/// folders and links is taken.
pub fn check(root: &Path, limits: Limits) -> Result<Vec<Entry>, InstallError> {
    let mut walk = Walk {
        root: root.canonicalize()?,
        limits,
        entries: Vec::new(),
        bytes: 0,
    };
    walk.folder(Path::new(""))?;
    Ok(walk.entries)
}

struct Walk {
    root: PathBuf,
    limits: Limits,
    entries: Vec<Entry>,
    bytes: u64,
}

impl Walk {
    fn folder(&mut self, below: &Path) -> Result<(), InstallError> {
        let mut names = Vec::new();
        for entry in fs::read_dir(self.root.join(below))? {
            names.push(entry?.file_name());
        }
        names.sort_unstable();
        for name in names.into_iter().filter(|name| name != ".git") {
            self.entry(below.join(name))?;
        }
        Ok(())
    }

    fn entry(&mut self, path: PathBuf) -> Result<(), InstallError> {
        if self.entries.len() >= self.limits.files {
            return Err(InstallError::invalid(format!(
                "It has more than {} files; Uncut installs plugins up to that many.",
                self.limits.files
            )));
        }
        let full = self.root.join(&path);
        let about = fs::symlink_metadata(&full)?;
        let mode = about.permissions().mode() & 0o777;
        if about.is_symlink() {
            let to = self.link(&path, &full)?;
            self.entries.push(Entry {
                path,
                kind: EntryKind::Link { to },
            });
            return Ok(());
        }
        if about.is_dir() {
            self.entries.push(Entry {
                path: path.clone(),
                kind: EntryKind::Folder { mode },
            });
            return self.folder(&path);
        }
        if !about.is_file() {
            return Err(InstallError::invalid(format!(
                "Its {} isn't a regular file or folder (a socket, pipe or device), so Uncut won't \
                 install it.",
                path.display()
            )));
        }
        self.bytes += about.len();
        if self.bytes > self.limits.bytes {
            return Err(InstallError::invalid(format!(
                "It's bigger than {} MB; Uncut installs plugins up to that size.",
                self.limits.bytes.div_ceil(1024 * 1024)
            )));
        }
        self.entries.push(Entry {
            path,
            kind: EntryKind::File { mode },
        });
        Ok(())
    }

    fn link(&self, path: &Path, full: &Path) -> Result<PathBuf, InstallError> {
        let to = fs::read_link(full)?;
        let target = full.canonicalize();
        if to.is_relative() && target.is_ok_and(|target| target.starts_with(&self.root)) {
            return Ok(to);
        }
        Err(InstallError::invalid(format!(
            "Its {} is a link to something outside the plugin's folder, so Uncut won't install it.",
            path.display()
        )))
    }
}

pub fn copy(from: &Path, to: &Path, entries: &[Entry]) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in entries {
        let target = to.join(&entry.path);
        match &entry.kind {
            EntryKind::Folder { mode } => {
                fs::create_dir_all(&target)?;
                fs::set_permissions(&target, fs::Permissions::from_mode(mode | 0o700))?;
            }
            EntryKind::File { mode } => {
                fs::copy(from.join(&entry.path), &target)?;
                let mode = (mode | 0o600) & 0o755;
                fs::set_permissions(&target, fs::Permissions::from_mode(mode))?;
            }
            EntryKind::Link { to } => symlink(to, &target)?,
        }
    }
    Ok(())
}

/// Files that go while it counts are no error.
pub fn bytes_below(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.metadata() {
            Ok(about) if about.is_dir() => bytes_below(&entry.path()),
            Ok(about) => about.len(),
            Err(_) => 0,
        })
        .sum()
}
