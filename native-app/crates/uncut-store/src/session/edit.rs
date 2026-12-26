use std::sync::Arc;

use serde_json::Value;
use uncut_compat::text::trim;
use uncut_core::arrange::{link_lines, with_links};
use uncut_core::edit::{LoggedEdit, USER, conflicts, inert_field_problem, name_problem};
use uncut_core::{Actor, Base, apply_edit};
use uncut_model::{JsonField, Op, Problem, Project, validate_ops};

use super::{EditRefusal, EditingSession, Next, RefusalKind, SessionError, Snapshot, Storage};
use crate::clock::iso_now;
use crate::history::{Author, Cursor, NewRow, RowKind};

/// A list of ops to make as one.
#[derive(Clone, Debug)]
pub struct Edit {
    /// As sent. The session checks them.
    pub ops: Value,
    /// The newest revision its author has seen. None: the project as it is now.
    pub base_revision: Option<i64>,
    /// What the history calls it.
    pub summary: Option<String>,
    /// None: the user's.
    pub agent: Option<AgentEdit>,
}

/// An edit by an agent. The edits of one turn are one step of undo.
#[derive(Clone, Debug)]
pub struct AgentEdit {
    /// The history knows which agent's turn it is (`History::turn_agent`).
    pub turn_id: String,
    /// Checks the edit and gives the project it would lead to, but changes nothing.
    pub is_dry_run: bool,
}

impl Edit {
    pub fn new(ops: Value) -> Self {
        Self {
            ops,
            base_revision: None,
            summary: None,
            agent: None,
        }
    }
}

impl AgentEdit {
    pub fn new(turn_id: impl Into<String>) -> Self {
        Self {
            turn_id: turn_id.into(),
            is_dry_run: false,
        }
    }
}

impl<S: Storage> EditingSession<S> {
    /// Makes an edit, or refuses it whole. The first check that fails is the answer.
    pub fn edit(&mut self, edit: &Edit) -> Result<Snapshot, SessionError> {
        let ops = read_ops(&edit.ops)?;
        self.refuse_future_base(edit.base_revision)?;
        let agent_id = match &edit.agent {
            Some(agent) => Some(self.owner_of(&agent.turn_id)?),
            None => None,
        };
        if let Some(agent_id) = &agent_id {
            self.refuse_unseen_changes(edit.base_revision, agent_id)?;
            self.refuse_inert_fields(&ops)?;
        }
        let synced = with_links(&self.project, &ops).map_err(EditRefusal::of_link)?;
        self.refuse_conflicts(&synced, edit.base_revision, agent_id.as_deref())?;
        let actor = match agent_id {
            Some(_) => Actor::Agent,
            None => Actor::User,
        };
        let project = apply_edit(Base::Project(&self.project), &synced, actor, &self.modules);
        let project = project.map_err(EditRefusal::of_edit)?;
        if let Some(problem) = name_problem(&project.name) {
            return Err(EditRefusal::of_problem(RefusalKind::Name, problem).into());
        }
        if edit.agent.as_ref().is_some_and(|agent| agent.is_dry_run) {
            return Ok(Snapshot {
                project,
                ..self.snapshot()
            });
        }
        let next = self.next_of_edit(edit, project, ops, synced, agent_id);
        self.commit(next)?;
        self.joined_turn = edit.agent.as_ref().map(|agent| agent.turn_id.clone());
        Ok(self.snapshot())
    }

    fn next_of_edit(
        &self,
        edit: &Edit,
        project: Arc<Project>,
        ops: Vec<Op>,
        synced: Vec<Op>,
        agent_id: Option<String>,
    ) -> Next {
        let lines = link_lines(&self.project, &ops, &synced);
        let label = edit
            .summary
            .as_deref()
            .map(trim)
            .filter(|text| !text.is_empty());
        let label = label.or(lines.first().map(String::as_str));
        let label = label.filter(|text| !text.is_empty()).unwrap_or("Edit");
        let at = iso_now();
        let turn_id = edit.agent.as_ref().map(|agent| agent.turn_id.clone());
        let row = NewRow {
            at: Some(at.clone()),
            lines: lines.clone(),
            turn_id: turn_id.clone(),
            summary: edit.summary.clone(),
            ops: Some(ops),
            author: author_of(edit),
            ..self.new_row(RowKind::Edit, label)
        };
        let mut log = self.log.clone();
        log.push(LoggedEdit {
            revision: row.revision,
            at,
            agent_id,
            ops: synced,
            turn_id,
            summary: edit.summary.clone().filter(|text| !text.is_empty()),
        });
        Next {
            project,
            log,
            row,
            cursor: self.cursor_after(edit),
        }
    }

    /// The later edits of a turn join its first one, so that one undo takes the whole turn back.
    fn cursor_after(&self, edit: &Edit) -> Cursor {
        let turn_id = edit.agent.as_ref().map(|agent| &agent.turn_id);
        if turn_id.is_some() && turn_id == self.joined_turn.as_ref() {
            return Cursor {
                future: Vec::new(),
                ..self.cursor.clone()
            };
        }
        self.next_step()
    }

    fn owner_of(&self, turn_id: &str) -> Result<String, SessionError> {
        let owner = self.storage.history().turn_agent(turn_id);
        owner.map_err(|error| self.failed(error).into())
    }

    fn refuse_future_base(&self, base: Option<i64>) -> Result<(), EditRefusal> {
        let Some(base) = base.filter(|base| *base > self.revision) else {
            return Ok(());
        };
        let message = format!(
            "baseRevision {base} is newer than the project (revision {})",
            self.revision
        );
        let problem = Problem::new(
            "base-revision",
            "/baseRevision",
            "a revision from the future",
        );
        Err(EditRefusal::new(
            RefusalKind::BaseRevision,
            message,
            vec![problem],
        ))
    }

    /// Undo, redo and reload aren't edits, so nobody can tell what they touched. An agent that
    /// planned its edit before one has to read the project again.
    fn refuse_unseen_changes(&self, base: Option<i64>, agent_id: &str) -> Result<(), EditRefusal> {
        let Some(base) = base else { return Ok(()) };
        let authors = self.authors();
        let unseen = self.unlogged.iter().filter(|change| change.revision > base);
        let words: Vec<_> = unseen
            .map(|change| change.words_for(agent_id, &authors))
            .collect();
        if words.is_empty() {
            return Ok(());
        }
        let what = words.join("; ");
        let message = format!(
            "The project changed after revision {base} ({what}). Read it again before editing."
        );
        let problem = Problem::new("conflict", "/", what);
        Err(EditRefusal::new(
            RefusalKind::Unseen,
            message,
            vec![problem],
        ))
    }

    fn refuse_inert_fields(&self, ops: &[Op]) -> Result<(), EditRefusal> {
        match inert_field_problem(&self.project, ops) {
            Some(problem) => Err(EditRefusal::of_problem(RefusalKind::Inert, problem)),
            None => Ok(()),
        }
    }

    fn refuse_conflicts(
        &self,
        ops: &[Op],
        base: Option<i64>,
        agent_id: Option<&str>,
    ) -> Result<(), EditRefusal> {
        let base = base.unwrap_or(self.revision);
        let author = agent_id.unwrap_or(USER);
        let changed = conflicts(&self.project, &self.log, ops, author, base);
        if changed.is_empty() {
            return Ok(());
        }
        Err(match agent_id {
            Some(_) => EditRefusal::of_agents_conflict(&changed, &self.authors()),
            None => EditRefusal::of_users_conflict(&changed),
        })
    }
}

fn read_ops(ops: &Value) -> Result<Vec<Op>, EditRefusal> {
    let malformed =
        |problems| EditRefusal::new(RefusalKind::Malformed, "The edit is malformed", problems);
    let problems = validate_ops(ops);
    if !problems.is_empty() {
        return Err(malformed(problems));
    }
    Vec::<Op>::from_value(ops.clone())
        .map_err(|error| malformed(vec![Problem::new("op", "/", error.to_string())]))
}

fn author_of(edit: &Edit) -> Author {
    if edit.agent.is_some() {
        return Author::Agent;
    }
    let ops = edit.ops.as_array().into_iter().flatten();
    if ops.into_iter().all(|op| op["op"] == "add_media") {
        Author::Import
    } else {
        Author::User
    }
}
