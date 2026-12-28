use std::collections::HashSet;

use super::{EditingSession, SessionError, Snapshot, Storage, UnloggedChange};
use crate::history::{Author, NewRow, Row, RowKind};

/// The edits that count as an agent's own when it takes one back.
#[derive(Clone, Debug)]
pub struct OwnEdits {
    pub agent: String,
    /// Those it had in this program.
    pub turns: HashSet<String>,
    /// Earlier edits are its own whichever program they were made in.
    pub known_to: i64,
}

/// An edit that an agent took back or put back.
#[derive(Clone, Debug)]
pub struct OwnStep {
    pub edit: String,
    pub snapshot: Snapshot,
}

#[derive(Debug)]
pub enum StepRefusal {
    Nothing,
    /// The newest change is somebody else's: what the history calls it.
    OfOthers(String),
    Session(SessionError),
}

impl OwnEdits {
    fn has(&self, agent: Option<&str>, turn: Option<&str>, revision: i64) -> bool {
        let is_known =
            revision <= self.known_to || turn.is_some_and(|turn| self.turns.contains(turn));
        is_known && agent == Some(self.agent.as_str())
    }
}

impl<S: Storage> EditingSession<S> {
    /// Takes back the last edit of an agent, also one within its turn. `turn` is the one it works in.
    pub fn undo_own(&mut self, own: &OwnEdits, turn: &str) -> Result<OwnStep, StepRefusal> {
        self.refuse_others(own)?;
        let last = self.log.last().ok_or(StepRefusal::Nothing)?;
        if !own.has(
            last.agent_id.as_deref(),
            last.turn_id.as_deref(),
            last.revision,
        ) {
            return Err(StepRefusal::OfOthers(self.label_of(last.revision)));
        }
        let revision = last.revision;
        let edit = self.label_of(revision);
        let row = self.own_row(RowKind::UndoTurn, format!("Took back \"{edit}\""), turn);
        let snapshot = self.take_out(revision, row).map_err(StepRefusal::Session)?;
        Ok(OwnStep { edit, snapshot })
    }

    /// Puts back what `undo_own` took back last.
    pub fn redo_own(&mut self, own: &OwnEdits, turn: &str) -> Result<OwnStep, StepRefusal> {
        self.refuse_others(own)?;
        let history = self.storage.history();
        let failed = |error| StepRefusal::Session(self.failed(error).into());
        let now = history.resolve(self.revision).map_err(failed)?;
        let undone = history.row(now).map_err(failed)?;
        let (Some(revision), Some(before)) = (undone.undone_edit(), undone.parent) else {
            return Err(StepRefusal::Nothing);
        };
        if !self.is_own(own, undone) {
            return Err(StepRefusal::Nothing);
        }
        let failed = |error: crate::ProjectError| StepRefusal::Session(error.into());
        let edit = self.label_of(revision);
        let restored = self.storage.restore(before).map_err(failed)?;
        let label = format!("Put back \"{edit}\"");
        let row = NewRow {
            target: Some(before),
            ..self.own_row(RowKind::Jump, label.clone(), turn)
        };
        let change = UnloggedChange::new(row.revision, label);
        let snapshot = self.bring_back(restored, row, self.next_step(), change);
        Ok(OwnStep {
            edit,
            snapshot: snapshot.map_err(failed)?,
        })
    }

    fn refuse_others(&self, own: &OwnEdits) -> Result<(), StepRefusal> {
        match self.storage.history().row(self.revision) {
            Ok(newest) if self.is_own(own, newest) => Ok(()),
            Ok(newest) if newest.kind != RowKind::Initial => {
                Err(StepRefusal::OfOthers(newest.label.clone()))
            }
            _ => Err(StepRefusal::Nothing),
        }
    }

    fn is_own(&self, own: &OwnEdits, row: &Row) -> bool {
        let turn = row.turn_id.as_deref();
        let turn = turn.filter(|_| row.author == Author::Agent);
        let agent = turn.and_then(|turn| self.storage.history().turn_agent(turn).ok());
        own.has(agent.as_deref(), turn, row.revision)
    }

    fn own_row(&self, kind: RowKind, label: String, turn: &str) -> NewRow {
        NewRow {
            author: Author::Agent,
            turn_id: Some(turn.to_owned()),
            ..self.new_row(kind, &label)
        }
    }

    fn label_of(&self, revision: i64) -> String {
        let row = self.storage.history().row(revision);
        row.map_or_else(|_| "an edit".to_owned(), |row| row.label.clone())
    }
}
