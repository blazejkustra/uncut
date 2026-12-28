use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};

use uncut_model::Problem;

/// Why a project couldn't be opened, read or saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Exists,
    InvalidName,
    InvalidPath,
    Missing,
    Invalid,
    ChangedOnDisk,
    Io,
    OpenElsewhere,
    /// A program that works for an agent alone has it, and didn't let go in time.
    AgentAtWork,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exists => "exists",
            Self::InvalidName => "invalid-name",
            Self::InvalidPath => "invalid-path",
            Self::Missing => "missing",
            Self::Invalid => "invalid",
            Self::ChangedOnDisk => "changed-on-disk",
            Self::Io => "io",
            Self::OpenElsewhere => "open-elsewhere",
            Self::AgentAtWork => "agent-at-work",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ProjectError {
    pub reason: Reason,
    pub message: String,
    pub folder: Option<PathBuf>,
    pub details: Vec<Problem>,
    /// The process that has the project open (`Reason::OpenElsewhere`, `Reason::AgentAtWork`).
    pub holder: Option<u32>,
}

impl ProjectError {
    pub(crate) fn new(reason: Reason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
            folder: None,
            details: Vec::new(),
            holder: None,
        }
    }

    pub(crate) fn at(mut self, folder: &Path) -> Self {
        self.folder = Some(folder.to_path_buf());
        self
    }

    pub(crate) fn with(mut self, details: Vec<Problem>) -> Self {
        self.details = details;
        self
    }

    pub(crate) fn io(folder: &Path, error: impl Display) -> Self {
        Self::new(Reason::Io, error.to_string()).at(folder)
    }

    /// `missing` says what isn't there when the path doesn't exist.
    pub(crate) fn reading(folder: &Path, error: &io::Error, missing: String) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::new(Reason::Missing, missing).at(folder),
            _ => Self::io(folder, error),
        }
    }
}
