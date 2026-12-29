//! Undo and redo of a whole turn: whether it can be done, and doing it.

use std::collections::{BTreeSet, HashMap, HashSet};

use uncut_core::edit::{TurnError, redo_turn};
use uncut_protocol::agent::{
    EditAt, NeededEdit, RedoState, Restored, Turn, TurnEdit, TurnStatus, TurnUndo, UndoState,
};
use uncut_protocol::{Answer, Refusal};
use uncut_store::session::{RefusalKind, SessionError, Snapshot};
use uncut_store::{EditingSession, iso_now};

use super::{Agents, Team};
use crate::cleanup;
use crate::hosts::on_project;
use crate::js::head;
use crate::refusals;

const GONE: &str = "Its edits aren't in the project's history any more: project.json was changed outside Uncut after it, an earlier version was restored from History, or they were undone with ⌘Z.";
const ONE_BY_ONE: &str = "Its edits were undone one by one.";
const PARTLY_GONE: &str =
    "Part of it is older than the history keeps, so it can't be undone as a whole any more.";

/// What the project's log says of the agents' turns.
#[derive(Debug, Default)]
pub(super) struct EditFacts {
    logged: HashMap<String, HashSet<i64>>,
    /// Of the turns that were undone in this opening.
    redo: HashMap<String, Result<(), String>>,
    /// Undoing these was refused, for this reason.
    blocked: HashMap<String, String>,
    undone_edits: HashSet<i64>,
    /// Everything after this revision is an edit of the log.
    pub settled_since: i64,
    needed_edits: HashMap<i64, String>,
}

/// Why a turn wasn't undone or redone.
pub enum TurnRefusal {
    Agent(Refusal),
    Session(SessionError),
}

impl From<Refusal> for TurnRefusal {
    fn from(refusal: Refusal) -> Self {
        Self::Agent(refusal)
    }
}

impl EditFacts {
    pub fn of(session: &EditingSession) -> Self {
        let mut logged: HashMap<String, HashSet<i64>> = HashMap::new();
        for edit in session.log() {
            if let Some(turn) = &edit.turn_id {
                logged
                    .entry(turn.clone())
                    .or_default()
                    .insert(edit.revision);
            }
        }
        let modules = session.storage().modules();
        let redo = session.undone().iter().map(|(turn, undone)| {
            let (project, log) = (session.project(), session.log());
            let redone = redo_turn(project, log, &undone.edits, undone.revision, modules);
            (
                turn.clone(),
                redone.map(drop).map_err(|error| why_not_redone(&error)),
            )
        });
        Self {
            redo: redo.collect(),
            logged,
            blocked: HashMap::new(),
            undone_edits: session.undone_edits(),
            settled_since: session.unlogged().last().map_or(0, |it| it.revision),
            needed_edits: HashMap::new(),
        }
    }

    pub fn state_of(&self, turn: &Turn) -> TurnUndo {
        let revisions: BTreeSet<i64> = turn.edits.iter().map(|edit| edit.revision).collect();
        let needed = revisions.iter().filter_map(|revision| {
            let reason = self.needed_edits.get(revision)?.clone();
            let revision = *revision;
            Some(NeededEdit { revision, reason })
        });
        let undone = revisions
            .iter()
            .filter(|revision| self.undone_edits.contains(revision));
        TurnUndo {
            needed_edits: needed.collect(),
            undone_edits: undone.copied().collect(),
            ..self.state_of_whole(turn)
        }
    }

    fn state_of_whole(&self, turn: &Turn) -> TurnUndo {
        if turn.status == TurnStatus::Running || turn.edits.is_empty() {
            return TurnUndo::new(UndoState::None);
        }
        let Some(logged) = self.logged.get(&turn.id) else {
            return match turn.undone_at {
                Some(_) => self.undone(&turn.id),
                None if turn.edits.iter().all(|it| self.is_undone(it)) => {
                    TurnUndo::because(UndoState::Unavailable, ONE_BY_ONE)
                }
                None => TurnUndo::because(UndoState::Unavailable, GONE),
            };
        };
        if !turn
            .edits
            .iter()
            .all(|edit| logged.contains(&edit.revision) || self.is_undone(edit))
        {
            return TurnUndo::because(UndoState::Unavailable, PARTLY_GONE);
        }
        match self.blocked.get(&turn.id) {
            Some(reason) => TurnUndo::because(UndoState::Blocked, reason),
            None => TurnUndo::new(UndoState::Available),
        }
    }

    fn is_undone(&self, edit: &TurnEdit) -> bool {
        self.undone_edits.contains(&edit.revision)
    }

    fn undone(&self, turn: &str) -> TurnUndo {
        let redo = self.redo.get(turn);
        TurnUndo {
            redo: redo.map(|redo| match redo {
                Ok(()) => RedoState::Available,
                Err(_) => RedoState::Blocked,
            }),
            redo_reason: redo.and_then(|redo| redo.clone().err()),
            ..TurnUndo::new(UndoState::Undone)
        }
    }
}

fn why_not_redone(error: &TurnError) -> String {
    match error {
        TurnError::Conflict(changed) => format!(
            "A later edit changed what it changed ({}). Undo that first.",
            changed.join(", ")
        ),
        TurnError::Depends(message) | TurnError::Refused(message) => message.clone(),
    }
}

fn why_needed(error: &SessionError) -> String {
    match error {
        SessionError::Refused(refusal) if refusal.kind == RefusalKind::Depends => {
            format!("{refusal}. Undo that first.")
        }
        error => error.to_string(),
    }
}

fn name(prompt: &str) -> String {
    match uncut_compat::text::utf16_len(prompt) > 80 {
        true => format!("\"{}...\"", head(prompt, 77)),
        false => format!("\"{prompt}\""),
    }
}

impl Agents {
    /// Takes back all edits of a turn, or none.
    pub fn undo_turn(&self, turn: String) -> Answer<Result<Snapshot, TurnRefusal>> {
        self.ask(move |team| Ok(team.undo_turn(&turn)))
    }

    /// Takes back one edit of a turn and keeps the others.
    pub fn undo_edit(&self, edit: EditAt) -> Answer<Result<Snapshot, TurnRefusal>> {
        self.ask(move |team| Ok(team.undo_edit(&edit)))
    }

    pub fn redo_turn(&self, turn: String) -> Answer<Result<Snapshot, TurnRefusal>> {
        self.ask(move |team| Ok(team.redo_turn(&turn)))
    }

    /// Brings back the graphics that the end of a turn put into the trash.
    pub fn restore_cleanup(&self, turn: String) -> Answer<Restored> {
        self.ask(move |team| team.restore_cleanup(&turn))
    }
}

impl Team {
    /// The agent of a turn, and the turn.
    fn find_turn(&mut self, id: &str) -> Result<(String, Turn), Refusal> {
        self.look();
        let loaded = self.loaded.as_ref().ok_or_else(refusals::no_project)?;
        let found = loaded.members.iter().find_map(|member| {
            let held = member.turns.iter().find(|held| held.turn.id == id)?;
            Some((member.info.id.clone(), Turn::clone(&held.turn)))
        });
        found.ok_or_else(|| refusals::unknown_turn("That turn isn't in this project's history."))
    }

    fn refuse_if_busy(&self, agent: &str, before: &str) -> Result<(), Refusal> {
        match self.member(agent).filter(|member| member.is_busy()) {
            Some(member) => Err(refusals::busy(format!(
                "Wait for {} to finish, or stop it, before {before}.",
                member.info.name
            ))),
            None => Ok(()),
        }
    }

    pub(super) fn refuse_new_chat_if_busy(&self, agent: &str) -> Result<(), Refusal> {
        self.refuse_if_busy(agent, "starting a new chat")
    }

    fn undo_turn(&mut self, id: &str) -> Result<Snapshot, TurnRefusal> {
        let (agent, turn) = self.find_turn(id)?;
        self.refuse_if_busy(&agent, "undoing its turn")?;
        let undo = self
            .loaded
            .as_ref()
            .map(|loaded| loaded.facts.state_of(&turn));
        if let Some(undo) = undo.filter(|undo| undo.state == UndoState::Unavailable) {
            let reason = undo.reason.unwrap_or_default();
            return Err(refusals::failed(format!("This turn can't be undone. {reason}")).into());
        }
        let label = format!("Undid your turn {}", name(&turn.prompt));
        let snapshot = match self.on_open(id, move |session, id| session.undo_turn(id, &label))? {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.block(id, &error);
                return Err(TurnRefusal::Session(error));
            }
        };
        let folder = self.folder().unwrap_or_default();
        if let Some(member) = self.member_mut(&agent) {
            member.change_turn(id, |turn| {
                turn.undone_at = Some(iso_now());
                let cleanup = turn.cleanup.as_mut();
                let cleanup = cleanup.filter(|cleanup| cleanup.restored != Some(true));
                if let Some(cleanup) = cleanup.filter(|cleanup| !cleanup.graphics.is_empty()) {
                    cleanup::restore(&folder, id, &cleanup.graphics);
                    cleanup.restored = Some(true);
                }
            });
        }
        self.settle_change(&agent);
        Ok(snapshot)
    }

    fn undo_edit(&mut self, at: &EditAt) -> Result<Snapshot, TurnRefusal> {
        let (agent, turn) = self.find_turn(&at.turn_id)?;
        self.refuse_if_busy(&agent, "undoing its edit")?;
        let edit = turn.edits.iter().find(|edit| edit.revision == at.revision);
        let edit =
            edit.ok_or_else(|| refusals::unknown_turn("That edit isn't in the turn any more."))?;
        let label = format!("Undid your edit {}", name(&edit.summary));
        let revision = at.revision;
        let undone = self.on_open(&turn.id, move |session, _| {
            session.undo_edit(revision, &label)
        })?;
        if let Err(error) = &undone
            && let Some(loaded) = &mut self.loaded
        {
            loaded
                .facts
                .needed_edits
                .insert(revision, why_needed(error));
        }
        self.settle_change(&agent);
        undone.map_err(TurnRefusal::Session)
    }

    fn redo_turn(&mut self, id: &str) -> Result<Snapshot, TurnRefusal> {
        let (agent, turn) = self.find_turn(id)?;
        self.refuse_if_busy(&agent, "redoing its turn")?;
        if turn.undone_at.is_none() {
            return Err(refusals::unknown_turn("That turn wasn't undone.").into());
        }
        let label = format!(
            "Redid your turn {} (its edits are back)",
            name(&turn.prompt)
        );
        let snapshot = self.on_open(id, move |session, id| session.redo_turn(id, &label))?;
        let snapshot = snapshot.map_err(TurnRefusal::Session)?;
        let stay_undone = self.loaded.as_ref().map(|it| it.facts.undone_edits.clone());
        let stay_undone = stay_undone.unwrap_or_default();
        if let Some(member) = self.member_mut(&agent) {
            member.change_turn(id, |turn| {
                turn.undone_at = None;
                turn.redone_at = Some(iso_now());
                turn.edits
                    .retain(|edit| !stay_undone.contains(&edit.revision));
                turn.edits
                    .iter_mut()
                    .for_each(|edit| edit.revision = snapshot.revision);
            });
        }
        self.settle_change(&agent);
        Ok(snapshot)
    }

    fn restore_cleanup(&mut self, id: &str) -> Result<Restored, Refusal> {
        let (agent, turn) = self.find_turn(id)?;
        let nothing = || refusals::unknown_turn("That turn moved nothing to the trash.");
        let cleanup = turn.cleanup.ok_or_else(nothing)?;
        let folder = self.folder().unwrap_or_default();
        let restored = cleanup::restore(&folder, id, &cleanup.graphics);
        if let Some(member) = self.member_mut(&agent) {
            member.change_turn(id, |turn| {
                if let Some(cleanup) = &mut turn.cleanup {
                    cleanup.restored = Some(true);
                }
            });
        }
        self.settle_change(&agent);
        Ok(Restored { restored })
    }

    fn on_open<T: Send + 'static>(
        &self,
        turn: &str,
        work: impl FnOnce(&mut EditingSession, &str) -> T + Send + 'static,
    ) -> Result<T, Refusal> {
        let turn = turn.to_string();
        let loaded = self.loaded.as_ref().ok_or_else(refusals::no_project)?;
        let desk = &*self.shared.hosts.desk;
        let done = on_project(desk, loaded.view.opening, move |session| {
            work(session, &turn)
        });
        done.ok_or_else(refusals::project_was_closed)
    }

    /// The turn's card says why it can't be undone, until the project changes.
    fn block(&mut self, turn: &str, error: &SessionError) {
        let reason = why_needed(error);
        if let Some(loaded) = &mut self.loaded {
            loaded.facts.blocked.insert(turn.to_string(), reason);
        }
        self.publish();
    }

    fn settle_change(&mut self, agent: &str) {
        self.look();
        self.save(agent);
        self.publish();
    }
}
