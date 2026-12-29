//! An edit that a tool plans itself, on the project as it is when the edit is made.

use std::collections::HashSet;

use serde_json::{Value, json};
use uncut_model::{JsonField, Op, Problem};
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;
use uncut_store::session::{AgentEdit, Edit, SessionError, Snapshot};

use super::ToolAnswer;
use crate::notes::{Reader, note_since};

const CHANGED: &str = "The user or another agent changed the project since your read; the revision above includes their changes. Keep them.";

/// Whose edit it is.
pub(crate) struct Editor {
    pub turn: String,
    pub reader: Reader,
    /// The newest revision it has read.
    pub seen_to: i64,
    /// The revisions it was given.
    pub given: HashSet<i64>,
}

/// What came of it.
#[derive(Debug, Default)]
pub(crate) struct Edited {
    pub answer: ToolAnswer,
    /// The answer shows the agent the project at this revision.
    pub given: Option<i64>,
    pub edit: Option<TurnEdit>,
    pub added_tracks: Vec<String>,
}

pub(crate) type Making = Box<dyn FnOnce(&mut EditingSession, &Editor) -> Edited + Send>;

/// What others changed since the agent last read the project.
pub(crate) struct Others {
    pub words: String,
    /// The agent knows the project at this revision now.
    pub given: Option<i64>,
}

impl Edited {
    pub fn refused(why: impl Into<String>) -> Self {
        ToolAnswer::refused(why).into()
    }
}

/// An answer that no edit goes with.
impl From<ToolAnswer> for Edited {
    fn from(answer: ToolAnswer) -> Self {
        Self {
            answer,
            ..Self::default()
        }
    }
}

impl Editor {
    /// Makes ops that were planned on the project of this session.
    pub fn make(
        &self,
        session: &mut EditingSession,
        ops: &[Op],
        summary: &str,
    ) -> Result<Snapshot, SessionError> {
        let ops = ops.iter().map(JsonField::to_value).collect();
        session.edit(&Edit {
            base_revision: Some(session.revision()),
            summary: Some(summary.to_string()),
            agent: Some(AgentEdit::new(&self.turn)),
            ..Edit::new(ops)
        })
    }

    pub fn others(&self, session: &mut EditingSession) -> Others {
        let note = note_since(session, self.seen_to, &self.reader);
        let is_all_known = note.text.is_empty() || note.shows_all;
        Others {
            given: is_all_known.then(|| session.revision()),
            words: note.text,
        }
    }

    /// The edit was refused. `note` says what the agent can do.
    pub fn refusal(
        &self,
        session: &mut EditingSession,
        error: &SessionError,
        note: &str,
    ) -> Edited {
        let mut answer = json!({
            "refused": error.to_string(),
            "details": problems_of(error),
            "revision": session.revision(),
        });
        let others = self.others(session);
        if !others.words.is_empty() {
            answer["userChanges"] = others.words.into();
        }
        answer["note"] = note.into();
        ToolAnswer::refused_with(&answer).into()
    }
}

impl Others {
    pub fn add_to(&self, answer: &mut Value) {
        if !self.words.is_empty() {
            answer["userChanges"] = self.words.as_str().into();
            answer["userNote"] = CHANGED.into();
        }
    }
}

pub(super) fn problems_of(error: &SessionError) -> Value {
    let problems = match error {
        SessionError::Refused(refusal) => refusal.problems.as_slice(),
        SessionError::Project(error) => error.details.as_slice(),
    };
    problems.iter().map(Problem::to_value).collect()
}
