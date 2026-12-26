use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::shipped;

/// The folder of a plugin.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    /// With no symlinks in its path.
    OnDisk(PathBuf),
    /// Inside this program, by its path below `plugins/`.
    Shipped(String),
}

/// Where the folders inside this program are shown to be.
const SHIPPED_ROOT: &str = "builtin:/";

impl Folder {
    /// The way approvals and the interface name it.
    pub fn shown(&self) -> String {
        match self {
            Self::OnDisk(path) => path.display().to_string(),
            Self::Shipped(path) => format!("{SHIPPED_ROOT}{path}"),
        }
    }

    pub fn name(&self) -> String {
        let shown = self.shown();
        let name = shown.rsplit('/').next().unwrap_or_default();
        name.to_string()
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::OnDisk(path) => Some(path),
            Self::Shipped(_) => None,
        }
    }

    /// A file at its top. One that is a link to somewhere else is refused, and so is one of more
    /// than `most` bytes.
    pub fn read(&self, name: &str, most: u64) -> Result<Vec<u8>, ReadProblem> {
        match self {
            Self::OnDisk(folder) => read_inside(folder, name, most),
            Self::Shipped(folder) => {
                let file = shipped::file(&format!("{folder}/{name}"));
                file.map(|bytes| bytes.into_owned())
                    .ok_or_else(|| ReadProblem::Unreadable(io::ErrorKind::NotFound.into()))
            }
        }
    }
}

#[derive(Debug)]
pub enum ReadProblem {
    LinksOutside,
    NoFile,
    TooBig,
    Unreadable(io::Error),
}

impl From<io::Error> for ReadProblem {
    fn from(error: io::Error) -> Self {
        Self::Unreadable(error)
    }
}

fn read_inside(folder: &Path, name: &str, most: u64) -> Result<Vec<u8>, ReadProblem> {
    let file = folder.join(name).canonicalize()?;
    if file.parent() != Some(folder) {
        return Err(ReadProblem::LinksOutside);
    }
    let about = fs::metadata(&file)?;
    if !about.is_file() {
        return Err(ReadProblem::NoFile);
    }
    if about.len() > most {
        return Err(ReadProblem::TooBig);
    }
    Ok(fs::read(&file)?)
}
