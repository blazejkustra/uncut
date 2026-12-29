use std::path::Path;

use rusqlite::ffi;
use uncut_model::FieldError;
use uncut_model::patch::PatchError;

use super::schema::SCHEMA_VERSION;

const UNSAVED: &str = "Undo and History work until the project is closed, but aren't saved.";

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("{}", sqlite_text(.0))]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0}")]
    Place(std::io::Error),
    #[error("unable to open database file")]
    CannotOpen,
    #[error("{0}")]
    Damaged(String),
    #[error(
        "history.db was made by a newer version of Uncut (format {0}; this one reads up to {SCHEMA_VERSION})"
    )]
    Newer(i64),
    /// Another process wrote to the file since this one read it.
    #[error("history.db was changed by another copy of Uncut")]
    Forked,
    #[error("revision {0} isn't in the history")]
    NoRevision(i64),
    #[error("revision {0} has no stored state")]
    NoState(i64),
    #[error("history has an alias cycle")]
    AliasCycle,
    #[error("history has a parent cycle")]
    ParentCycle,
    #[error("revision {revision} isn't after the head ({head})")]
    NotAfterHead { revision: i64, head: i64 },
    #[error("a {0} needs the revision it restores")]
    NoTarget(&'static str),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Shape(#[from] FieldError),
    #[error(transparent)]
    Patch(#[from] PatchError),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum When {
    Opening,
    Writing,
}

impl HistoryError {
    pub(super) fn opening(error: rusqlite::Error, path: &Path) -> Self {
        let names_path = sqlite_text(&error).ends_with(&format!(": {}", path.display()))
            && code_of(&error) == Some(ffi::SQLITE_CANTOPEN);
        if names_path {
            Self::CannotOpen
        } else {
            Self::Sqlite(error)
        }
    }

    /// SQLite's primary result code, for trouble with the file itself.
    pub(super) fn code(&self) -> Option<i32> {
        match self {
            Self::Sqlite(error) => code_of(error),
            Self::CannotOpen => Some(ffi::SQLITE_CANTOPEN),
            Self::Damaged(_) => Some(ffi::SQLITE_CORRUPT),
            _ => None,
        }
    }

    pub(super) fn is_about_the_file(&self) -> bool {
        self.code().is_some() || matches!(self, Self::Forked)
    }

    /// Why the history isn't saved, and what the user can do about it.
    pub(super) fn explain(&self, when: When) -> String {
        if let Self::Forked = self {
            return "history.db is also being changed by another copy of Uncut (another window or app on this project), so this one's history continues in memory and the two don't mix. Undo and History work until the project is closed, but aren't saved.".to_string();
        }
        if let Self::Newer(_) = self {
            return format!("{self}. {UNSAVED}");
        }
        let (reason, advice) = match self.code() {
            Some(ffi::SQLITE_BUSY | ffi::SQLITE_LOCKED) => (
                "history.db is in use by another program (it's locked).".to_string(),
                " Close the other program, then open the project again.",
            ),
            Some(ffi::SQLITE_CORRUPT | ffi::SQLITE_NOTADB) => (
                format!("history.db is damaged ({self})."),
                " Move history.db out of the project folder to start a new one.",
            ),
            Some(ffi::SQLITE_READONLY | ffi::SQLITE_CANTOPEN | ffi::SQLITE_AUTH) => (
                format!("history.db can't be written in this folder ({self})."),
                "",
            ),
            Some(ffi::SQLITE_FULL) => (
                "The disk is full, so history.db can't grow.".to_string(),
                "",
            ),
            _ => {
                let verb = match when {
                    When::Opening => "opened",
                    When::Writing => "written",
                };
                (format!("history.db can't be {verb} ({self})."), "")
            }
        };
        format!("{reason} {UNSAVED}{advice}")
    }
}

fn code_of(error: &rusqlite::Error) -> Option<i32> {
    error
        .sqlite_error()
        .map(|error| error.extended_code.get() & 0xff)
}

/// SQLite's own words, without what rusqlite adds.
fn sqlite_text(error: &rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(_, Some(message)) => message.clone(),
        rusqlite::Error::SqlInputError { msg, .. } => msg.clone(),
        other => other.to_string(),
    }
}
