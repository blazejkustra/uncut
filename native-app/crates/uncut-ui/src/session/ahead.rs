//! The project as it will be once the service has answered: edits show at once, and the next one is
//! planned on them.

use std::sync::Arc;

use uncut_core::Timeline;
use uncut_protocol::Edit;

use crate::timeline::board::Board;

/// More steps than anybody takes back before the first answer.
const MOST_KNOWN: usize = 10;

#[derive(Clone)]
pub struct State {
    pub timeline: Arc<Timeline>,
    pub board: Arc<Board>,
}

impl State {
    pub fn new(timeline: Timeline) -> Self {
        let board = Board::new(&timeline);
        Self {
            timeline: Arc::new(timeline),
            board: Arc::new(board),
        }
    }

    /// None when the project can't take the edit, which the service will say.
    fn with(&self, edit: &Edit) -> Option<Self> {
        let project = self.board.desk().draft(&edit.ops).ok()?;
        Some(Self::new(Timeline::new(&project)))
    }
}

#[derive(Clone)]
pub enum Kind {
    Undo,
    Redo,
    Edit(Edit),
}

/// What the user did and the service has yet to answer.
pub struct Step {
    pub id: u64,
    pub kind: Kind,
    pub is_sent: bool,
}

/// The project now, with the states that undo and redo lead to, as far as they are known here.
#[derive(Clone)]
pub struct Versions {
    past: Vec<State>,
    pub now: State,
    future: Vec<State>,
}

impl Versions {
    pub fn new(now: State) -> Self {
        Self {
            past: Vec::new(),
            now,
            future: Vec::new(),
        }
    }

    /// Takes the state that a step led to.
    pub fn go(&mut self, kind: &Kind, to: State) {
        let from = std::mem::replace(&mut self.now, to);
        match kind {
            Kind::Edit(_) => {
                self.future.clear();
                self.past.push(from);
            }
            Kind::Undo => {
                self.past.pop();
                self.future.push(from);
            }
            Kind::Redo => {
                self.future.pop();
                self.past.push(from);
            }
        }
        for known in [&mut self.past, &mut self.future] {
            let too_many = known.len().saturating_sub(MOST_KNOWN);
            known.drain(..too_many);
        }
    }

    /// The state after these steps.
    pub fn after<'a>(&self, steps: impl Iterator<Item = &'a Step>) -> State {
        let mut versions = self.clone();
        for Step { kind, .. } in steps {
            let to = match kind {
                Kind::Edit(edit) => versions.now.with(edit),
                Kind::Undo => versions.past.last().cloned(),
                Kind::Redo => versions.future.last().cloned(),
            };
            if let Some(to) = to {
                versions.go(kind, to);
            }
        }
        versions.now
    }
}

/// Of the steps after an edit, the undo that takes that edit back.
pub fn undo_of_first(after: &[Step]) -> Option<usize> {
    let mut edits = 0;
    for (at, step) in after.iter().enumerate() {
        match step.kind {
            Kind::Undo if edits == 0 => return Some(at),
            Kind::Undo => edits -= 1,
            Kind::Edit(_) | Kind::Redo => edits += 1,
        }
    }
    None
}
