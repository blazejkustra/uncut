//! The way back from a `project.json` that isn't a project any more. The broken file is never
//! written over: it stays beside the new one.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use uncut_model::{FileWriter, Project, validate_project};

use crate::error::{ProjectError, Reason};
use crate::explained::summary;
use crate::handover::take_lock;
use crate::history::{HISTORY_FILE, History, Row};
use crate::in_project::{new_file_in_project, write_in_project};
use crate::open_project::OpenProject;
use crate::projects::{PROJECT_FILE, Projects, read_text, real_folder};

const MOST_LOOKED_AT: usize = 50;
const MOST_SET_ASIDE: usize = 100;

/// What is known of a project whose file can't be used.
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    /// Sentences for the user.
    pub why: String,
    /// The newest version of the history that is a whole project.
    pub last_good: Option<Row>,
}

impl Projects {
    /// Nothing when the file is fine.
    pub fn broken(&self, folder: &Path) -> Result<Option<Broken>, ProjectError> {
        let folder = real_folder(folder, "The project folder")?;
        let error = match self.read(&folder) {
            Ok(_) => return Ok(None),
            Err(error) if error.reason == Reason::Invalid => error,
            Err(error) => return Err(error),
        };
        Ok(Some(Broken {
            why: explain(&error),
            last_good: self.last_good(&folder).map(|(row, _)| row),
        }))
    }

    /// Opens a project whose file is broken at its last good version.
    pub fn open_last_good(&self, folder: &Path) -> Result<OpenProject, ProjectError> {
        let folder = real_folder(folder, "The project folder")?;
        let lock = take_lock(&folder, self.gives_way())?;
        if self.is_broken(&folder)? {
            let (_, project) = self.last_good(&folder).ok_or_else(|| {
                let message = "The history of this project has no version that can be opened.";
                ProjectError::new(Reason::Missing, message).at(&folder)
            })?;
            replace_broken(&folder, &FileWriter::default().text_of(&project))?;
        }
        let file = self.read(&folder)?;
        Ok(OpenProject::begin(self.clone(), folder, file, lock, false))
    }

    pub(crate) fn is_broken(&self, folder: &Path) -> Result<bool, ProjectError> {
        match self.read(folder) {
            Ok(_) => Ok(false),
            Err(error) if error.reason == Reason::Invalid => Ok(true),
            Err(error) => Err(error),
        }
    }

    fn last_good(&self, folder: &Path) -> Option<(Row, Arc<Project>)> {
        if !folder.join(HISTORY_FILE).is_file() {
            return None;
        }
        let mut history = History::open(folder);
        let rows: Vec<Row> = history.rows().rev().take(MOST_LOOKED_AT).cloned().collect();
        rows.into_iter().find_map(|row| {
            let state: Arc<Value> = history.state_at(row.revision).ok()?;
            let is_whole = validate_project(&state, self.modules()).is_empty();
            let project = history.project_at(row.revision).ok()?;
            is_whole.then_some((row, project))
        })
    }
}

/// What is wrong with the project's file, in sentences.
pub fn explain(error: &ProjectError) -> String {
    let text = error.folder.as_deref().map(read_text);
    let text = text.and_then(Result::ok).unwrap_or_default();
    summary(&text, &error.details)
}

pub(crate) fn replace_broken(folder: &Path, text: &str) -> Result<(), ProjectError> {
    let failed = |error: io::Error| ProjectError::io(folder, error);
    let broken = fs::read(folder.join(PROJECT_FILE)).map_err(failed)?;
    set_aside(folder, &broken).map_err(failed)?;
    write_in_project(folder, PROJECT_FILE, text).map_err(failed)
}

fn set_aside(folder: &Path, broken: &[u8]) -> io::Result<()> {
    let names = (2..MOST_SET_ASIDE).map(|number| format!("project (broken {number}).json"));
    for name in std::iter::once("project (broken).json".to_owned()).chain(names) {
        match new_file_in_project(folder, name, broken) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            done => return done.map(drop),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
