//! The open project as the server keeps it: edits by the user and by agents, checked in the order
//! of the TypeScript app, with undo, redo and whole turns taken out and put back.

mod authors;
mod edit;
mod own_steps;
mod refusal;
mod storage;
mod unlogged;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uncut_core::edit::{LoggedEdit, RedoneTurn, redo_turn, undo_edit, undo_turn};
use uncut_core::links::legacy_link_ops;
use uncut_model::{JsonField, Modules, Problem, Project, validate_project};

pub use edit::{AgentEdit, Edit};
pub use own_steps::{OwnEdits, OwnStep, StepRefusal};
pub use refusal::{EditRefusal, RefusalKind, SessionError};
pub use storage::Storage;
pub use unlogged::{StepNote, UnloggedChange};

use crate::clock::iso_now;
use crate::history::{Author, Cursor, History, HistoryError, NewRow, RowKind, one_edit};
use crate::{OpenProject, ProjectError, Reason, Restored};
use authors::Authors;

/// The project as it is now, for everyone who shows it.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub project: Arc<Project>,
    pub revision: i64,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Why undo can't go further, when there is more to say than that nothing was done yet.
    pub undo_stop: Option<&'static str>,
    /// Why the history isn't saved.
    pub history_problem: Option<String>,
}

/// A turn taken back with `undo_turn`: its edits as they were, and the revision without them.
#[derive(Clone, Debug)]
pub struct UndoneTurn {
    pub edits: Vec<LoggedEdit>,
    pub revision: i64,
}

/// Edits one project, one call at a time. A call returns when its revision is stored, which waits
/// for the disk: keep it off the interface's thread. After an error nothing has changed.
#[derive(Debug)]
pub struct EditingSession<S = OpenProject> {
    modules: Arc<Modules>,
    storage: S,
    project: Arc<Project>,
    revision: i64,
    opened_at: i64,
    cursor: Cursor,
    initial: Arc<Project>,
    log: Vec<LoggedEdit>,
    unlogged: Vec<UnloggedChange>,
    undone: HashMap<String, UndoneTurn>,
    /// The turn whose first edit is the last step of undo: its next edits join that step.
    joined_turn: Option<String>,
}

/// A revision to store, and what the session is after it.
struct Next {
    project: Arc<Project>,
    log: Vec<LoggedEdit>,
    row: NewRow,
    cursor: Cursor,
}

impl EditingSession {
    /// The one-way links of old projects become links, as one step of undo.
    pub fn new(open: OpenProject) -> Self {
        let mut session = Self {
            modules: Arc::clone(open.modules()),
            project: Arc::clone(open.project()),
            revision: open.revision(),
            opened_at: open.revision(),
            cursor: open.cursor().clone(),
            initial: Arc::clone(open.initial()),
            log: open.log().to_vec(),
            unlogged: vec![UnloggedChange::loaded(open.revision(), open.loaded())],
            undone: HashMap::new(),
            joined_turn: None,
            storage: open,
        };
        if let Err(error) = session.convert_links() {
            tracing::error!("couldn't convert linkedTo to links: {error}");
        }
        session
    }

    /// Goes on for a reader who had this project before in sessions that are over, and saw all that
    /// happened from `since` on. `missed` is what happened right before that.
    pub fn resume(&mut self, since: i64, missed: Option<&str>) {
        self.opened_at = since;
        self.unlogged = missed
            .map(|what| UnloggedChange::new(since, what))
            .into_iter()
            .collect();
        let newest = self.log.last();
        let newest = newest.filter(|edit| edit.revision == self.revision);
        self.joined_turn = newest.and_then(|edit| edit.turn_id.clone());
    }

    /// Reads `project.json` again after a change from outside, which undo can't cross. False:
    /// nothing changed but the layout of the text.
    pub fn reload(&mut self) -> Result<bool, ProjectError> {
        if !self.storage.reload()? {
            return Ok(false);
        }
        let open = &self.storage;
        self.project = Arc::clone(open.project());
        self.revision = open.revision();
        self.cursor = open.cursor().clone();
        self.initial = Arc::clone(open.initial());
        self.log = open.log().to_vec();
        self.unlogged
            .push(UnloggedChange::loaded(open.revision(), open.loaded()));
        self.joined_turn = None;
        Ok(true)
    }
}

impl EditingSession<History> {
    /// Edits a valid project that has no folder. Its history goes where `history` keeps it.
    pub fn without_folder(
        modules: Arc<Modules>,
        project: Arc<Project>,
        mut history: History,
    ) -> Self {
        let label = "Created the project";
        let row = NewRow::new(0, RowKind::Initial, Author::User, label);
        let cursor = history.record_or_forget(&row, &project, &Cursor::default());
        Self {
            modules,
            storage: history,
            initial: Arc::clone(&project),
            project,
            revision: 0,
            opened_at: 0,
            cursor,
            log: Vec::new(),
            unlogged: vec![UnloggedChange::new(0, "The project was opened")],
            undone: HashMap::new(),
            joined_turn: None,
        }
    }
}

impl<S: Storage> EditingSession<S> {
    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    /// Gives the storage back, and with it the project's lock.
    pub fn close(self) -> S {
        self.storage
    }

    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }

    pub fn revision(&self) -> i64 {
        self.revision
    }

    /// The revision the project was opened at.
    pub fn opened_at(&self) -> i64 {
        self.opened_at
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            project: Arc::clone(&self.project),
            revision: self.revision,
            can_undo: !self.cursor.past.is_empty(),
            can_redo: !self.cursor.future.is_empty(),
            undo_stop: self.storage.undo_stop(),
            history_problem: self.storage.history().problem().map(str::to_owned),
        }
    }

    /// The project that `log` starts from.
    pub fn initial(&self) -> &Arc<Project> {
        &self.initial
    }

    /// The edits that led from `initial` to the project as it is now.
    pub fn log(&self) -> &[LoggedEdit] {
        &self.log
    }

    /// What changed the project since it was opened without being an edit of the log.
    pub fn unlogged(&self) -> &[UnloggedChange] {
        &self.unlogged
    }

    /// An unlogged change as one agent reads it: its own edits are "your", those of others are named.
    pub fn words_for(&self, change: &UnloggedChange, agent_id: &str) -> String {
        change.words_for(agent_id, &self.authors())
    }

    /// The turns `redo_turn` can put back.
    pub fn undone(&self) -> &HashMap<String, UndoneTurn> {
        &self.undone
    }

    /// The one-way links of an old project become links. Nothing that plays changes.
    pub fn convert_links(&mut self) -> Result<Snapshot, SessionError> {
        let ops = legacy_link_ops(&self.project);
        if ops.is_empty() {
            return Ok(self.snapshot());
        }
        let edit = Edit {
            summary: Some("Linked clips and sounds now edit together".to_owned()),
            ..Edit::new(ops.to_value())
        };
        self.edit(&edit)
    }

    /// Without anything to undo, nothing happens.
    pub fn undo(&mut self) -> Result<Snapshot, ProjectError> {
        let mut cursor = self.cursor.clone();
        let Some(target) = cursor.past.pop() else {
            return Ok(self.snapshot());
        };
        cursor.future.push(self.revision);
        self.step(RowKind::Undo, "Undo", target, cursor)
    }

    /// Without anything to redo, nothing happens.
    pub fn redo(&mut self) -> Result<Snapshot, ProjectError> {
        let mut cursor = self.cursor.clone();
        let Some(target) = cursor.future.pop() else {
            return Ok(self.snapshot());
        };
        cursor.past.push(self.revision);
        self.step(RowKind::Redo, "Redo", target, cursor)
    }

    fn step(
        &mut self,
        kind: RowKind,
        label: &str,
        target: i64,
        cursor: Cursor,
    ) -> Result<Snapshot, ProjectError> {
        let restored = self.storage.restore(target)?;
        let row = NewRow {
            target: Some(target),
            ..self.new_row(kind, label)
        };
        let is_undo = kind == RowKind::Undo;
        let (longer, shorter) = if is_undo {
            (&self.log, &restored.log)
        } else {
            (&restored.log, &self.log)
        };
        let change = UnloggedChange::of_step(row.revision, is_undo, longer, shorter);
        self.bring_back(restored, row, cursor, change)
    }

    /// Makes the project what it was at a revision, as a new revision. Refused when that isn't a
    /// valid project any more.
    pub fn go_back_to(&mut self, revision: i64) -> Result<Snapshot, SessionError> {
        let history = self.storage.history();
        let past = self.known(revision, history.row(revision))?.clone();
        let target = self.known(revision, history.resolve(revision))?;
        if target == self.known(revision, history.resolve(self.revision))? {
            return Ok(self.snapshot());
        }
        let restored = self.storage.restore(target)?;
        self.require_valid(
            &restored.project,
            "That version can't be restored: it isn't a valid project any more",
        )?;
        let label = format!("Went back to \"{}\"", past.label);
        let line = format!(
            "Restored the project as it was at revision {revision} ({})",
            past.at
        );
        let row = NewRow {
            lines: vec![line],
            target: Some(target),
            ..self.new_row(RowKind::Jump, &label)
        };
        let what = format!(
            "Went back to an earlier version from History (revision {revision}: {})",
            past.label
        );
        let change = UnloggedChange::new(row.revision, what);
        Ok(self.bring_back(restored, row, self.next_step(), change)?)
    }

    /// The project as it was at a revision. Changes nothing.
    pub fn project_at(&mut self, revision: i64) -> Result<Arc<Project>, ProjectError> {
        self.known(revision, self.storage.history().row(revision))?;
        Ok(self.storage.restore(revision)?.project)
    }

    fn bring_back(
        &mut self,
        restored: Restored,
        row: NewRow,
        cursor: Cursor,
        change: UnloggedChange,
    ) -> Result<Snapshot, ProjectError> {
        self.commit(Next {
            project: restored.project,
            log: restored.log,
            row,
            cursor,
        })?;
        self.initial = restored.initial;
        self.joined_turn = None;
        self.unlogged.push(change);
        Ok(self.snapshot())
    }

    /// Takes back every edit of a turn and keeps the later ones, as one step of undo. Refused when a
    /// later edit builds on the turn. `label` says what happened, in the history and to agents.
    pub fn undo_turn(&mut self, turn_id: &str, label: &str) -> Result<Snapshot, SessionError> {
        let (project, log) = undo_turn(
            &self.initial,
            &self.project,
            &self.log,
            turn_id,
            &self.modules,
        )
        .map_err(EditRefusal::of_undone_turn)?;
        self.require_valid(&project, "Undoing the turn would make the project invalid")?;
        let edits = self.log.iter();
        let edits = edits.filter(|edit| edit.turn_id.as_deref() == Some(turn_id));
        let edits = edits.cloned().collect();
        let row = NewRow {
            undo_turn: Some(turn_id.to_owned()),
            ..self.new_row(RowKind::UndoTurn, label)
        };
        let cursor = self.next_step();
        self.commit(Next {
            project,
            log,
            row,
            cursor,
        })?;
        self.finish_turn(label);
        let revision = self.revision;
        self.undone
            .insert(turn_id.to_owned(), UndoneTurn { edits, revision });
        Ok(self.snapshot())
    }

    /// Takes back one edit and keeps the later ones, as one step of undo. Refused when a later edit
    /// builds on it.
    pub fn undo_edit(&mut self, revision: i64, label: &str) -> Result<Snapshot, SessionError> {
        self.take_out(revision, self.new_row(RowKind::UndoTurn, label))
    }

    fn take_out(&mut self, revision: i64, row: NewRow) -> Result<Snapshot, SessionError> {
        let (initial, log) = (&self.initial, &self.log);
        let (project, log) = undo_edit(initial, &self.project, log, revision, &self.modules)
            .map_err(EditRefusal::of_undone_turn)?;
        self.require_valid(&project, "Undoing the edit would make the project invalid")?;
        let label = row.label.clone();
        let row = NewRow {
            undo_turn: Some(one_edit(revision)),
            ..row
        };
        let cursor = self.next_step();
        self.commit(Next {
            project,
            log,
            row,
            cursor,
        })?;
        self.finish_turn(&label);
        Ok(self.snapshot())
    }

    /// The edits that `undo_edit` took out of the project as it is, by revision.
    pub fn undone_edits(&self) -> HashSet<i64> {
        let undone = self.storage.history().undone_edits_at(self.revision);
        undone.unwrap_or_else(|error| {
            tracing::warn!("can't tell which edits were undone: {error}");
            HashSet::new()
        })
    }

    /// Puts back a turn that `undo_turn` took out since the project was opened, as one edit by the
    /// user. Refused when later edits changed what the turn changed.
    pub fn redo_turn(&mut self, turn_id: &str, label: &str) -> Result<Snapshot, SessionError> {
        let Some(undone) = self.undone.get(turn_id) else {
            let message = "The turn can't be redone: it wasn't undone since the project was opened";
            let problem = Problem::new("edit", "/", "nothing to redo");
            return Err(EditRefusal::new(RefusalKind::Edit, message, vec![problem]).into());
        };
        let redone = redo_turn(
            &self.project,
            &self.log,
            &undone.edits,
            undone.revision,
            &self.modules,
        );
        let RedoneTurn {
            project,
            ops,
            summary,
        } = redone.map_err(EditRefusal::of_redone_turn)?;
        self.require_valid(&project, "Redoing the turn would make the project invalid")?;
        let at = iso_now();
        let row = NewRow {
            at: Some(at.clone()),
            lines: vec![label.to_owned()],
            turn_id: Some(turn_id.to_owned()),
            summary: Some(summary.clone()),
            ops: Some(ops.clone()),
            ..self.new_row(RowKind::Edit, label)
        };
        let entry = LoggedEdit {
            revision: row.revision,
            at,
            agent_id: None,
            ops,
            turn_id: Some(turn_id.to_owned()),
            summary: Some(summary),
        };
        let mut log = self.log.clone();
        log.push(entry);
        let cursor = self.next_step();
        self.commit(Next {
            project,
            log,
            row,
            cursor,
        })?;
        self.finish_turn(label);
        self.undone.remove(turn_id);
        Ok(self.snapshot())
    }

    fn finish_turn(&mut self, label: &str) {
        self.joined_turn = None;
        self.unlogged
            .push(UnloggedChange::new(self.revision, label));
    }

    fn new_row(&self, kind: RowKind, label: &str) -> NewRow {
        NewRow::new(self.revision + 1, kind, Author::User, label)
    }

    /// Where undo goes after a change that is a step of its own.
    fn next_step(&self) -> Cursor {
        let mut cursor = self.cursor.clone();
        cursor.past.push(self.revision);
        cursor.future.clear();
        cursor
    }

    fn commit(&mut self, next: Next) -> Result<(), ProjectError> {
        self.cursor = self.storage.save(&next.project, &next.row, next.cursor)?;
        self.project = next.project;
        self.revision = next.row.revision;
        self.log = next.log;
        Ok(())
    }

    fn require_valid(&self, project: &Project, message: &str) -> Result<(), EditRefusal> {
        let problems = validate_project(&project.to_value(), &self.modules);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(EditRefusal::new(RefusalKind::Invalid, message, problems))
        }
    }

    /// A revision that isn't in the history is the caller's mistake, unlike other trouble with it.
    fn known<T>(&self, revision: i64, found: Result<T, HistoryError>) -> Result<T, ProjectError> {
        found.map_err(|error| match error {
            HistoryError::NoRevision(_) => {
                let message = format!("Revision {revision} isn't in this project's history");
                self.at_folder(ProjectError::new(Reason::Missing, message))
            }
            error => self.failed(error),
        })
    }

    fn failed(&self, error: HistoryError) -> ProjectError {
        self.at_folder(ProjectError::new(Reason::Io, error.to_string()))
    }

    fn at_folder(&self, error: ProjectError) -> ProjectError {
        match self.storage.folder() {
            Some(folder) => error.at(folder),
            None => error,
        }
    }

    fn authors(&self) -> Authors {
        Authors::read(self.storage.history().agent_list())
    }
}
