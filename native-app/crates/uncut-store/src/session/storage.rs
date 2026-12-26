use std::path::Path;
use std::sync::Arc;

use uncut_model::{JsonField, Project};

use crate::history::{Cursor, History, NewRow};
use crate::open_project::restore;
use crate::{OpenProject, ProjectError, Restored};

/// Where an editing session keeps the project and its history.
pub trait Storage {
    /// Keeps a project that has passed validation, and its revision. Gives the cursor back without
    /// the revisions that the history no longer has.
    fn save(
        &mut self,
        project: &Arc<Project>,
        row: &NewRow,
        cursor: Cursor,
    ) -> Result<Cursor, ProjectError>;

    /// The project as it was at a revision, with the edits that led there.
    fn restore(&mut self, revision: i64) -> Result<Restored, ProjectError>;

    fn history(&self) -> &History;

    fn folder(&self) -> Option<&Path>;

    /// Why undo can't go further, when there is more to say than that nothing was done yet.
    fn undo_stop(&self) -> Option<&'static str>;
}

impl Storage for OpenProject {
    fn save(
        &mut self,
        project: &Arc<Project>,
        row: &NewRow,
        cursor: Cursor,
    ) -> Result<Cursor, ProjectError> {
        self.save(Arc::clone(project), row, cursor)?;
        Ok(self.cursor().clone())
    }

    fn restore(&mut self, revision: i64) -> Result<Restored, ProjectError> {
        self.restore(revision)
    }

    fn history(&self) -> &History {
        self.history()
    }

    fn folder(&self) -> Option<&Path> {
        Some(self.folder())
    }

    fn undo_stop(&self) -> Option<&'static str> {
        self.undo_stop()
    }
}

/// A project without a folder: the history alone keeps it.
impl Storage for History {
    fn save(
        &mut self,
        project: &Arc<Project>,
        row: &NewRow,
        cursor: Cursor,
    ) -> Result<Cursor, ProjectError> {
        Ok(self.record_or_forget(row, &Arc::new(project.to_value()), &cursor))
    }

    fn restore(&mut self, revision: i64) -> Result<Restored, ProjectError> {
        restore(self, revision)
    }

    fn history(&self) -> &History {
        self
    }

    fn folder(&self) -> Option<&Path> {
        None
    }

    fn undo_stop(&self) -> Option<&'static str> {
        None
    }
}
