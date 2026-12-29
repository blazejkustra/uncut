use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uncut_compat::json;
use uncut_core::text::has_shipped_fonts;
use uncut_model::{FileWriter, FolderId, JsonField, Modules, Project};

use crate::clock::iso_now;
use crate::error::{ProjectError, Reason};
use crate::file_lock::FileLock;
use crate::history::{Author, Cursor, History, HistoryError, LoggedEdit, NewRow, Row, RowKind};
use crate::in_project::{new_file_in_project, write_in_project};
use crate::outside::outside_lines;
use crate::pending::PendingRow;
use crate::projects::{PROJECT_FILE, ProjectFile, Projects, read_text};
use crate::recovery::replace_broken;

/// `project.json` from before the first change made here. The TypeScript app may not open a later one.
const OLD_VERSION: &str = "project (old Uncut).json";
const OUTSIDE_LABEL: &str = "Changed outside Uncut";
const OUTSIDE_STOP: &str = "Undo stops at the change made to project.json outside Uncut, so it isn't lost by accident. To go back further, pick an earlier version in History.";
const LOST: &str = "This project was replaced, or opened by another program, while it was open here, so nothing was saved. Close it and open it again.";
const COMPACTED_STOP: &str = "Older steps aren't kept: History keeps the last 1000 changes.";

/// How `project.json` last came from the disk. An agent that read the project before has to read
/// it again, and the text says why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loaded {
    /// The history starts here.
    New,
    Unchanged,
    /// Changed outside Uncut while it was closed.
    Changed(Vec<String>),
    /// Changed outside Uncut while it was open.
    Reloaded(Vec<String>),
}

impl fmt::Display for Loaded {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::New => write!(formatter, "The project was opened"),
            Self::Unchanged => write!(
                formatter,
                "The project was closed and opened again (nothing changed in between)"
            ),
            Self::Changed(lines) => write!(
                formatter,
                "The project was closed and opened again, and project.json had been changed outside Uncut ({})",
                lines.join("; ")
            ),
            Self::Reloaded(lines) => write!(
                formatter,
                "Reloaded project.json after it was changed outside Uncut ({})",
                lines.join("; ")
            ),
        }
    }
}

/// A revision brought back from the history.
#[derive(Clone, Debug)]
pub struct Restored {
    pub project: Arc<Project>,
    /// The project the log starts from.
    pub initial: Arc<Project>,
    pub log: Vec<LoggedEdit>,
}

/// A revision in the list of the History panel.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub row: Row,
    /// Whether the project as it is now grew from it.
    pub is_current: bool,
}

/// A project folder that this process holds the lock of. Dropping it closes the history and then
/// gives the lock back.
#[derive(Debug)]
pub struct OpenProject {
    projects: Projects,
    folder: PathBuf,
    /// Of the folder as it was opened. Another one can be in its place by now.
    folder_id: Option<FolderId>,
    contents: Contents,
    writer: FileWriter,
    history: History,
    lock: Option<FileLock>,
}

#[derive(Debug)]
struct Contents {
    project: Arc<Project>,
    revision: i64,
    cursor: Cursor,
    initial: Arc<Project>,
    log: Vec<LoggedEdit>,
    loaded: Loaded,
    /// `project.json` as this process last read or wrote it.
    text: String,
}

impl OpenProject {
    pub(crate) fn begin(
        projects: Projects,
        folder: PathBuf,
        file: ProjectFile,
        lock: Option<FileLock>,
        is_new: bool,
    ) -> Self {
        let mut history = History::open(&folder);
        let start = Start {
            file: &file,
            pending: PendingRow::read(&folder),
            newest_shown: projects.newest_shown(&folder),
            is_new,
        };
        let contents = start.contents(&mut history).unwrap_or_else(|error| {
            tracing::error!("history of {} can't be used: {error}", folder.display());
            history.abandon(&error);
            start.without_history(&mut history)
        });
        if history.is_saved() {
            PendingRow::remove(&folder);
        }
        let open = Self {
            projects,
            folder_id: FolderId::of(&folder).ok(),
            folder,
            contents,
            writer: FileWriter::default(),
            history,
            lock,
        };
        if is_new || !open.projects.gives_way() {
            open.projects
                .recents()
                .touch(&open.folder, &open.contents.project.name);
        }
        open.note_shown();
        open
    }

    /// Opens the same folder again, keeping its lock. After an error it stays open as it was.
    pub fn reopen(&mut self) -> Result<(), ProjectError> {
        let file = self.projects.read(&self.folder)?;
        let reopened = Self::begin(
            self.projects.clone(),
            self.folder.clone(),
            file,
            None,
            false,
        );
        let Self {
            contents, history, ..
        } = reopened;
        self.contents = contents;
        self.history = history;
        Ok(())
    }

    /// Puts the project as it is here in the place of a file that something outside Uncut broke.
    pub fn replace_broken_file(&mut self) -> Result<(), ProjectError> {
        if self.projects.is_broken(&self.folder)? {
            replace_broken(&self.folder, &self.contents.text)?;
        }
        Ok(())
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// `project.json` as this process last read or wrote it.
    pub(crate) fn text(&self) -> &str {
        &self.contents.text
    }

    pub fn project(&self) -> &Arc<Project> {
        &self.contents.project
    }

    pub fn revision(&self) -> i64 {
        self.contents.revision
    }

    /// Where undo and redo go.
    pub fn cursor(&self) -> &Cursor {
        &self.contents.cursor
    }

    /// The project that `log` starts from.
    pub fn initial(&self) -> &Arc<Project> {
        &self.contents.initial
    }

    /// The edits up to the revision the project was loaded at. Later ones are the session's to keep.
    pub fn log(&self) -> &[LoggedEdit] {
        &self.contents.log
    }

    pub fn loaded(&self) -> &Loaded {
        &self.contents.loaded
    }

    pub fn modules(&self) -> &Arc<Modules> {
        self.projects.modules()
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn history_mut(&mut self) -> &mut History {
        &mut self.history
    }

    /// Why undo can't go further, when there is more to say than that nothing was done yet.
    pub fn undo_stop(&self) -> Option<&'static str> {
        if !self.contents.cursor.past.is_empty() {
            return None;
        }
        match self.history.boundary_of(self.contents.revision).ok()?.kind {
            RowKind::External => Some(OUTSIDE_STOP),
            RowKind::Initial => None,
            _ => Some(COMPACTED_STOP),
        }
    }

    /// The newest entries of the history first, without the steps of undo and redo, and how many
    /// there are in all.
    pub fn history_entries(&self, limit: usize) -> (Vec<HistoryEntry>, usize) {
        let is_listed = |row: &&Row| !matches!(row.kind, RowKind::Undo | RowKind::Redo);
        let lineage = self.history.lineage(self.contents.revision);
        let entries = self
            .history
            .rows()
            .rev()
            .filter(is_listed)
            .take(limit)
            .map(|row| HistoryEntry {
                row: row.clone(),
                is_current: lineage.contains(&row.revision),
            })
            .collect();
        (entries, self.history.rows().filter(is_listed).count())
    }

    /// Whether `project.json` isn't what this process last read or wrote. Saving is refused then,
    /// until `reload`.
    pub fn is_changed_on_disk(&self) -> bool {
        read_text(&self.folder).ok().as_ref() != Some(&self.contents.text)
    }

    /// Saves a project that has passed validation, and then adds its revision to the history. When
    /// this returns, both are on disk. Trouble with the history isn't an error: see
    /// `History::problem`.
    pub fn save(
        &mut self,
        project: Arc<Project>,
        row: &NewRow,
        cursor: Cursor,
    ) -> Result<(), ProjectError> {
        if !self.is_still_held() {
            return Err(ProjectError::new(Reason::OpenElsewhere, LOST).at(&self.folder));
        }
        if self.is_changed_on_disk() {
            let message = "project.json was changed outside Uncut; reload it before editing";
            return Err(ProjectError::new(Reason::ChangedOnDisk, message).at(&self.folder));
        }
        let text = self.writer.text_of(&project);
        let row = NewRow {
            at: Some(row.at.clone().unwrap_or_else(iso_now)),
            ..row.clone()
        };
        self.keep_old_version();
        self.announce(&row, &cursor, &text);
        if let Err(error) = write_in_project(&self.folder, PROJECT_FILE, &text) {
            PendingRow::remove(&self.folder);
            return Err(ProjectError::io(&self.folder, error));
        }
        let is_renamed = project.name != self.contents.project.name;
        self.contents.text = text;
        self.contents.project = Arc::clone(&project);
        self.record(&row, &project, cursor);
        PendingRow::remove(&self.folder);
        self.after_change(is_renamed);
        Ok(())
    }

    /// Whether the folder is the one that was opened and nobody else took it over.
    fn is_still_held(&mut self) -> bool {
        let Ok(now) = FolderId::of(&self.folder) else {
            return true;
        };
        let is_replaced = self.folder_id.is_some_and(|opened| opened.is_beside(now));
        !is_replaced && self.lock.as_mut().is_none_or(FileLock::hold_on)
    }

    /// Once for a project that wasn't made here.
    fn keep_old_version(&self) {
        if has_shipped_fonts(&self.contents.project) {
            return;
        }
        let text = self.contents.text.as_bytes();
        match new_file_in_project(&self.folder, OLD_VERSION, text) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                tracing::warn!("there is no copy for the older Uncut: {error}");
            }
            _ => {}
        }
    }

    /// Leaves word of a revision that is about to be saved, so that a crash halfway doesn't lose its
    /// row. Without the word the revision is saved all the same.
    fn announce(&self, row: &NewRow, cursor: &Cursor, text: &str) {
        if !self.history.is_saved() {
            return;
        }
        let pending = PendingRow::new(self.history.head(), text, row, cursor);
        if let Err(error) = pending.write(&self.folder) {
            tracing::warn!("a crash now would lose a row of the history: {error}");
        }
    }

    /// Reads `project.json` again. A change from outside is a revision that undo stops at. A file
    /// that isn't a project is refused, and the project stays as it was. False: nothing changed but
    /// the layout of the text.
    pub fn reload(&mut self) -> Result<bool, ProjectError> {
        let file = self.projects.read(&self.folder)?;
        let before = Arc::clone(&self.contents.project);
        if json::equal(&before.to_value(), &file.value) {
            self.contents.text = file.text;
            return Ok(false);
        }
        let lines = outside_lines(&before, &file.project);
        let revision = self.contents.revision + 1;
        self.contents = Contents {
            project: Arc::clone(&file.project),
            revision,
            cursor: Cursor::default(),
            initial: file.project,
            log: Vec::new(),
            loaded: Loaded::Reloaded(lines.clone()),
            text: file.text,
        };
        let row = outside_row(revision, lines);
        let project = Arc::clone(&self.contents.project);
        self.record(&row, &project, Cursor::default());
        self.after_change(self.contents.project.name != before.name);
        Ok(true)
    }

    /// The project as it was at a revision, with the edits that led there.
    pub fn restore(&mut self, revision: i64) -> Result<Restored, ProjectError> {
        restore(&mut self.history, revision).map_err(|error| error.at(&self.folder))
    }

    fn record(&mut self, row: &NewRow, project: &Arc<Project>, cursor: Cursor) {
        self.contents.revision = row.revision;
        self.contents.cursor = self.history.record_or_forget(row, project, &cursor);
    }

    fn after_change(&self, is_renamed: bool) {
        if is_renamed {
            self.projects
                .recents()
                .touch(&self.folder, &self.contents.project.name);
        }
        self.note_shown();
    }

    fn note_shown(&self) {
        self.projects
            .note_shown(&self.folder, self.contents.revision);
    }
}

/// The project as it was at a revision, with the edits that led there.
pub(crate) fn restore(history: &mut History, revision: i64) -> Result<Restored, ProjectError> {
    read_revision(history, revision).map_err(|error| {
        let message = format!("The history can't bring back revision {revision}: {error}");
        ProjectError::new(Reason::Io, message)
    })
}

fn read_revision(history: &mut History, revision: i64) -> Result<Restored, HistoryError> {
    let project = history.project_at(revision)?;
    let log = history.log_at(revision)?;
    Ok(Restored {
        project,
        initial: history.project_at(log.initial)?,
        log: log.edits,
    })
}

fn outside_row(revision: i64, lines: Vec<String>) -> NewRow {
    NewRow {
        lines,
        ..NewRow::new(revision, RowKind::External, Author::External, OUTSIDE_LABEL)
    }
}

/// Brings a project's file and its history together.
struct Start<'a> {
    file: &'a ProjectFile,
    pending: Option<PendingRow>,
    newest_shown: i64,
    is_new: bool,
}

impl Start<'_> {
    fn contents(&self, history: &mut History) -> Result<Contents, HistoryError> {
        let Some(head) = history.head().filter(|_| !self.is_new) else {
            let newest = history.head().unwrap_or(-1).max(self.newest_shown);
            return self.first_revision(history, newest + 1);
        };
        let head = self.finish_save(history, head);
        if json::equal(&*history.state_at(head)?, &self.file.value) {
            let restored = read_revision(history, head)?;
            return Ok(Contents {
                cursor: history.cursor(),
                initial: restored.initial,
                log: restored.log,
                ..self.at(head, Loaded::Unchanged)
            });
        }
        let lines = outside_lines(&*history.project_at(head)?, &self.file.project);
        let row = outside_row(head + 1, lines.clone());
        history.record(&row, &self.file.value, &Cursor::default())?;
        Ok(self.at(head + 1, Loaded::Changed(lines)))
    }

    /// Adds the row of an edit that a crash kept from the history, and gives the newest revision.
    fn finish_save(&self, history: &mut History, head: i64) -> i64 {
        let is_missing =
            |pending: &&PendingRow| pending.head == Some(head) && pending.led_to(&self.file.text);
        let Some(PendingRow { row, cursor, .. }) = self.pending.as_ref().filter(is_missing) else {
            return head;
        };
        match history.record(row, &self.file.value, cursor) {
            Ok(_) => row.revision,
            Err(error) => {
                tracing::error!("the row of revision {} is lost: {error}", row.revision);
                head
            }
        }
    }

    fn first_revision(
        &self,
        history: &mut History,
        revision: i64,
    ) -> Result<Contents, HistoryError> {
        let (author, label) = if self.is_new {
            (Author::User, "Created the project")
        } else {
            (
                Author::Import,
                "Opened project.json: the history starts here",
            )
        };
        let row = NewRow::new(revision, RowKind::Initial, author, label);
        history.record(&row, &self.file.value, &Cursor::default())?;
        Ok(self.at(revision, Loaded::New))
    }

    fn without_history(&self, history: &mut History) -> Contents {
        let revision = self.newest_shown + 1;
        self.first_revision(history, revision)
            .unwrap_or_else(|error| {
                tracing::error!("the history can't start in memory: {error}");
                self.at(revision, Loaded::New)
            })
    }

    fn at(&self, revision: i64, loaded: Loaded) -> Contents {
        Contents {
            project: Arc::clone(&self.file.project),
            revision,
            cursor: Cursor::default(),
            initial: Arc::clone(&self.file.project),
            log: Vec::new(),
            loaded,
            text: self.file.text.clone(),
        }
    }
}
