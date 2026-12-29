//! `history.db`: the project's revisions, the places undo and redo go to, and the agents' turns.
//!
//! `project.json` is the truth, and this file only says how the project got there. An edit is
//! stored as a patch to the revision before it, with a full state now and then. Undo, redo and a
//! jump store nothing but the revision they bring back. No trouble with the file is an error for
//! the caller: the history goes on in memory, and `problem` says why.

mod agents;
mod compact;
mod memory;
mod problem;
mod row;
mod schema;
mod states;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use rusqlite::{Connection, OptionalExtension, named_params};
use serde_json::Value;
use uncut_compat::json;
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Op, Project};

pub use agents::{AgentChange, AgentField, AgentRecord, DEFAULT_AGENT_ID, TurnRecord};
pub use problem::HistoryError;
pub use row::{Author, Cursor, Log, NewRow, Row, RowKind, one_edit};
pub use schema::SCHEMA_VERSION;
pub use states::State;
pub use uncut_core::edit::LoggedEdit;

use crate::clock::iso_now;
use crate::in_project::check_history_files;
use compact::Compaction;
use problem::When;
use row::ROW_COLUMNS;
use states::RecentStates;

pub const HISTORY_FILE: &str = "history.db";

const RECENT_STATES: usize = 8;
const REBUILT_STATES: usize = 4;

const SET_META: &str = "INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value";

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Revisions kept, not counting undo, redo and jumps.
    pub rows: usize,
    /// A full state is stored after this many patches in a row.
    pub patches: i64,
    /// How long a write waits for another program before the history moves to memory.
    pub patience: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            rows: 1000,
            patches: 50,
            patience: Duration::from_secs(1),
        }
    }
}

#[derive(Debug)]
pub struct History {
    db: Connection,
    file: PathBuf,
    limits: Limits,
    rows: BTreeMap<i64, Row>,
    meta: IndexMap<String, String>,
    states: RecentStates,
    /// Older states that were read from the file.
    rebuilt: RecentStates,
    problem: Option<String>,
}

/// How a revision's state is stored.
struct Stored {
    parent: Option<i64>,
    is_boundary: bool,
    depth: i64,
    patch: Option<String>,
    snapshot: Option<String>,
}

/// What `record` wrote, to repeat in memory once it is on disk.
struct Recorded {
    row: Row,
    compaction: Option<Compaction>,
    cursor: Cursor,
}

impl History {
    /// Opens the project folder's history, or starts one. In memory when the file can't be used.
    pub fn open(folder: &Path) -> Self {
        Self::open_with(folder, Limits::default())
    }

    pub fn open_with(folder: &Path, limits: Limits) -> Self {
        let file = folder.join(HISTORY_FILE);
        let opened = check_history_files(folder)
            .map_err(HistoryError::Place)
            .and_then(|()| schema::open_file(&file, limits.patience));
        let (db, problem) = match opened {
            Ok(db) => (db, None),
            Err(error) => (schema::open_in_memory(), Some(error.explain(When::Opening))),
        };
        let mut history = Self {
            problem,
            file,
            ..Self::on(db, limits)
        };
        if let Err(error) = history.load() {
            history.start_in_memory(&error);
        }
        history
    }

    /// A history that nothing keeps, of a project without a folder.
    pub fn in_memory() -> Self {
        Self::on(schema::open_in_memory(), Limits::default())
    }

    fn on(db: Connection, limits: Limits) -> Self {
        Self {
            db,
            file: PathBuf::new(),
            limits,
            rows: BTreeMap::new(),
            meta: IndexMap::new(),
            states: RecentStates::of(RECENT_STATES),
            rebuilt: RecentStates::of(REBUILT_STATES),
            problem: None,
        }
    }

    fn load(&mut self) -> Result<(), HistoryError> {
        self.states.clear();
        self.rebuilt.clear();
        self.rows = self
            .db
            .prepare(&format!(
                "SELECT {ROW_COLUMNS} FROM revisions ORDER BY revision"
            ))?
            .query_map([], Row::read)?
            .map(|row| row.map(|row| (row.revision, row)))
            .collect::<Result<_, _>>()?;
        self.meta = self
            .db
            .prepare("SELECT key, value FROM meta")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        if self.meta.contains_key("head") && self.head().is_none() {
            return Err(HistoryError::Damaged(
                "the head isn't a revision".to_string(),
            ));
        }
        Ok(())
    }

    /// Whether changes reach the file. When they don't, `problem` says why.
    pub fn is_saved(&self) -> bool {
        self.problem.is_none()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The newest revision, if there is any.
    pub fn head(&self) -> Option<i64> {
        self.meta.get("head")?.parse().ok()
    }

    pub fn cursor(&self) -> Cursor {
        Cursor {
            past: self.revisions_in("past"),
            future: self.revisions_in("future"),
        }
    }

    fn revisions_in(&self, key: &str) -> Vec<i64> {
        let stored = self.meta.get(key).map_or("[]", String::as_str);
        let list: Vec<Value> = serde_json::from_str(stored).unwrap_or_default();
        list.iter()
            .filter_map(Value::as_i64)
            .filter(|revision| self.rows.contains_key(revision))
            .collect()
    }

    pub fn row(&self, revision: i64) -> Result<&Row, HistoryError> {
        self.rows
            .get(&revision)
            .ok_or(HistoryError::NoRevision(revision))
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Every revision, the oldest first.
    pub fn rows(&self) -> impl DoubleEndedIterator<Item = &Row> {
        self.rows.values()
    }

    /// The revision whose stored state this one has.
    pub fn resolve(&self, revision: i64) -> Result<i64, HistoryError> {
        let mut row = self.row(revision)?;
        for _ in 0..=self.rows.len() {
            match row.parent {
                Some(parent) if row.kind.is_alias() && !row.is_stored => row = self.row(parent)?,
                _ => return Ok(row.revision),
            }
        }
        Err(HistoryError::AliasCycle)
    }

    /// The project's JSON as it was at a revision.
    pub fn state_at(&mut self, revision: i64) -> Result<Arc<Value>, HistoryError> {
        Ok(self.find_state(revision)?.json())
    }

    /// The project as it was at a revision.
    pub fn project_at(&mut self, revision: i64) -> Result<Arc<Project>, HistoryError> {
        self.find_state(revision)?.project()
    }

    fn find_state(&mut self, revision: i64) -> Result<State, HistoryError> {
        if let Some(state) = self.states.get(revision) {
            return Ok(state);
        }
        let stored = self.resolve(revision)?;
        let is_only_on_disk = self.is_only_on_disk(stored)?;
        let known = match self.states.get(stored) {
            None if is_only_on_disk => self.rebuilt.get(stored),
            known => known,
        };
        let state = match known {
            Some(state) => state,
            None => self.rebuild(stored)?,
        };
        if is_only_on_disk && !self.rebuilt.has(stored) {
            self.rebuilt.remember(stored, state.clone());
        }
        self.states.remember(revision, state.clone());
        Ok(state)
    }

    /// Whether a state is read from the file alone. One that builds on a recent state can have its
    /// fields in another order, which a locked section compares as the TypeScript app does.
    fn is_only_on_disk(&self, stored: i64) -> Result<bool, HistoryError> {
        let mut at = stored;
        for _ in 0..=self.rows.len() {
            if self.states.has(at) {
                return Ok(false);
            }
            let row = self.row(at)?;
            match row.parent {
                Some(parent) if row.depth > 0 => at = self.resolve(parent)?,
                _ => return Ok(true),
            }
        }
        Err(HistoryError::ParentCycle)
    }

    fn rebuild(&self, stored: i64) -> Result<State, HistoryError> {
        let mut patches = Vec::new();
        let mut at = stored;
        let base = loop {
            if let Some(state) = self.states.get(at) {
                break Arc::unwrap_or_clone(state.json());
            }
            let (patch, snapshot) = self.stored_state(at)?;
            if let Some(snapshot) = snapshot {
                break json::parse(&snapshot)?;
            }
            let parent = self.row(at)?.parent;
            let (Some(patch), Some(parent)) = (patch, parent) else {
                return Err(HistoryError::NoState(at));
            };
            if patches.len() > self.rows.len() {
                return Err(HistoryError::ParentCycle);
            }
            patches.push(patch);
            at = self.resolve(parent)?;
        };
        let state = patches
            .iter()
            .rev()
            .try_fold(base, |state, patch| apply_patch(state, patch))?;
        Ok(State::from(&Arc::new(state)))
    }

    fn stored_state(
        &self,
        revision: i64,
    ) -> Result<(Option<String>, Option<String>), HistoryError> {
        let stored = self
            .db
            .prepare_cached("SELECT patch, snapshot FROM revisions WHERE revision = ?")?
            .query_row([revision], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        Ok(stored.unwrap_or_default())
    }

    /// The edits since the last boundary that were taken back one by one, by revision.
    pub fn undone_edits_at(&self, revision: i64) -> Result<HashSet<i64>, HistoryError> {
        let chain = self.chain(revision)?.into_iter();
        Ok(chain.filter_map(Row::undone_edit).collect())
    }

    /// The edits since the last boundary that a revision still has, without the undone ones.
    pub fn log_at(&self, revision: i64) -> Result<Log, HistoryError> {
        let chain = self.chain(revision)?;
        let (initial, chain) = chain
            .split_last()
            .ok_or(HistoryError::NoRevision(revision))?;
        let undone_edits = self.undone_edits_at(revision)?;
        let mut undone = HashSet::new();
        let mut kept = Vec::new();
        for row in chain {
            if row.kind == RowKind::UndoTurn {
                undone.extend(row.undo_turn.as_ref());
            }
            let is_undone = undone_edits.contains(&row.revision)
                || row
                    .turn_id
                    .as_ref()
                    .is_some_and(|turn| undone.contains(turn));
            if row.kind == RowKind::Edit && !is_undone {
                kept.push(*row);
            }
        }
        Ok(Log {
            initial: initial.revision,
            edits: kept
                .into_iter()
                .rev()
                .map(|row| self.logged_edit(row))
                .collect::<Result<_, _>>()?,
        })
    }

    /// From a revision back to the boundary it starts from, that one included.
    fn chain(&self, revision: i64) -> Result<Vec<&Row>, HistoryError> {
        let mut chain = vec![self.row(revision)?];
        while let Some(parent) = chain
            .last()
            .filter(|row| !row.is_boundary)
            .and_then(|row| row.parent)
        {
            if chain.len() > self.rows.len() {
                return Err(HistoryError::ParentCycle);
            }
            chain.push(self.row(parent)?);
        }
        Ok(chain)
    }

    fn logged_edit(&self, row: &Row) -> Result<LoggedEdit, HistoryError> {
        let ops: Option<String> = self
            .db
            .prepare_cached("SELECT ops FROM revisions WHERE revision = ?")?
            .query_row([row.revision], |row| row.get(0))?;
        let ops = match ops {
            Some(ops) => Vec::<Op>::from_value(json::parse(&ops)?)?,
            None => Vec::new(),
        };
        let agent_id = match (row.author, &row.turn_id) {
            (Author::Agent, Some(turn)) => Some(self.turn_agent(turn)?),
            (Author::Agent, None) => Some(DEFAULT_AGENT_ID.to_string()),
            _ => None,
        };
        Ok(LoggedEdit {
            revision: row.revision,
            at: row.at.clone(),
            agent_id,
            ops,
            turn_id: row.turn_id.clone(),
            summary: row.summary.clone(),
        })
    }

    /// The revision undo can't cross on the way back from this one.
    pub fn boundary_of(&self, revision: i64) -> Result<&Row, HistoryError> {
        let chain = self.chain(revision)?;
        chain
            .last()
            .copied()
            .ok_or(HistoryError::NoRevision(revision))
    }

    /// The revisions the project grew from to reach this one, through changes from outside.
    pub fn lineage(&self, revision: i64) -> HashSet<i64> {
        let mut lineage = HashSet::new();
        let mut next = self.rows.get(&revision);
        while let Some(row) = next.filter(|row| lineage.insert(row.revision)) {
            next = row.parent.and_then(|parent| self.rows.get(&parent));
        }
        lineage
    }

    /// Adds a revision and moves the cursor, in one transaction. Gives the cursor back without the
    /// revisions that a compaction dropped.
    pub fn record(
        &mut self,
        row: &NewRow,
        state: impl Into<State>,
        cursor: &Cursor,
    ) -> Result<Cursor, HistoryError> {
        let state = state.into();
        let recorded = self.write(|history| history.insert(row, &state, cursor))?;
        let revision = recorded.row.revision;
        self.rows.insert(revision, recorded.row);
        if let Some(compaction) = recorded.compaction {
            self.drop_compacted(compaction);
        }
        self.remember_cursor(revision, &recorded.cursor);
        self.states.remember(revision, state);
        Ok(recorded.cursor)
    }

    /// `record` for a project that is saved already: trouble with the history costs only the steps
    /// of undo.
    pub(crate) fn record_or_forget(
        &mut self,
        row: &NewRow,
        state: impl Into<State>,
        cursor: &Cursor,
    ) -> Cursor {
        self.record(row, state, cursor).unwrap_or_else(|error| {
            let revision = row.revision;
            tracing::error!("history: couldn't record revision {revision}: {error}");
            Cursor::default()
        })
    }

    fn insert(
        &mut self,
        new: &NewRow,
        state: &State,
        cursor: &Cursor,
    ) -> Result<Recorded, HistoryError> {
        let revision = new.revision;
        if let Some(head) = self.head().filter(|head| revision <= *head) {
            return Err(HistoryError::NotAfterHead { revision, head });
        }
        let stored = self.how_to_store(new, state)?;
        let at = new.at.clone().unwrap_or_else(iso_now);
        self.insert_row(new, &stored, &at)?;
        let row = Row {
            revision,
            at,
            kind: new.kind,
            author: new.author,
            turn_id: new.turn_id.clone(),
            summary: new.summary.clone(),
            label: new.label.clone(),
            lines: new.lines.clone(),
            parent: stored.parent,
            is_boundary: stored.is_boundary,
            undo_turn: new.undo_turn.clone(),
            depth: stored.depth,
            is_stored: stored.patch.is_some() || stored.snapshot.is_some(),
        };
        let compaction = self.plan_compaction(&row, state)?;
        if let Some(compaction) = &compaction {
            self.write_compaction(compaction)?;
        }
        let oldest = compaction.as_ref().map_or(i64::MIN, |plan| plan.cut);
        let is_kept =
            |other: &i64| *other == revision || (*other >= oldest && self.rows.contains_key(other));
        let cursor = Cursor {
            past: cursor.past.iter().copied().filter(is_kept).collect(),
            future: cursor.future.iter().copied().filter(is_kept).collect(),
        };
        self.write_cursor(revision, &cursor)?;
        Ok(Recorded {
            row,
            compaction,
            cursor,
        })
    }

    fn how_to_store(&mut self, new: &NewRow, state: &State) -> Result<Stored, HistoryError> {
        if new.kind.is_alias() {
            let target = new
                .target
                .ok_or(HistoryError::NoTarget(new.kind.as_str()))?;
            let parent = self.resolve(target)?;
            return Ok(Stored {
                parent: Some(parent),
                is_boundary: false,
                depth: self.row(parent)?.depth,
                patch: None,
                snapshot: None,
            });
        }
        let snapshot = |parent, is_boundary| Stored {
            parent,
            is_boundary,
            depth: 0,
            patch: None,
            snapshot: Some(state.text()),
        };
        let head = match (new.kind, self.head()) {
            (RowKind::External, head) => return Ok(snapshot(head, true)),
            (RowKind::Initial, _) | (_, None) => return Ok(snapshot(None, true)),
            (_, Some(head)) => head,
        };
        let depth = self.row(head)?.depth + 1;
        if depth >= self.limits.patches {
            return Ok(snapshot(Some(head), false));
        }
        let patch = self.find_state(head)?.patch_to(state).to_value();
        Ok(Stored {
            parent: Some(head),
            is_boundary: false,
            depth,
            patch: Some(json::stringify(&patch)),
            snapshot: None,
        })
    }

    fn insert_row(&self, new: &NewRow, stored: &Stored, at: &str) -> Result<(), HistoryError> {
        let lines: Value = new.lines.iter().map(String::as_str).collect();
        let ops = new.ops.as_ref().map(|ops| json::stringify(&ops.to_value()));
        self.db
            .prepare_cached(
                "INSERT INTO revisions (revision, at, kind, author, turn_id, summary, label, lines, parent, boundary, undo_turn, depth, ops, patch, snapshot)
                 VALUES (:revision, :at, :kind, :author, :turn_id, :summary, :label, :lines, :parent, :boundary, :undo_turn, :depth, :ops, :patch, :snapshot)",
            )?
            .execute(named_params! {
                ":revision": new.revision,
                ":at": at,
                ":kind": new.kind,
                ":author": new.author,
                ":turn_id": new.turn_id,
                ":summary": new.summary,
                ":label": new.label,
                ":lines": json::stringify(&lines),
                ":parent": stored.parent,
                ":boundary": stored.is_boundary,
                ":undo_turn": new.undo_turn,
                ":depth": stored.depth,
                ":ops": ops,
                ":patch": stored.patch,
                ":snapshot": stored.snapshot,
            })?;
        Ok(())
    }

    fn write_cursor(&self, head: i64, cursor: &Cursor) -> Result<(), HistoryError> {
        for (key, value) in cursor_meta(head, cursor) {
            self.db.prepare_cached(SET_META)?.execute([key, &value])?;
        }
        Ok(())
    }

    fn remember_cursor(&mut self, head: i64, cursor: &Cursor) {
        for (key, value) in cursor_meta(head, cursor) {
            self.meta.insert(key.to_string(), value);
        }
    }
}

fn cursor_meta(head: i64, cursor: &Cursor) -> [(&'static str, String); 3] {
    let list = |revisions: &[i64]| Value::from(revisions).to_string();
    [
        ("head", head.to_string()),
        ("past", list(&cursor.past)),
        ("future", list(&cursor.future)),
    ]
}

fn apply_patch(state: Value, patch: &str) -> Result<Value, HistoryError> {
    let patch = Patch::from_value(&json::parse(patch)?)?;
    Ok(patch.apply(state)?)
}
