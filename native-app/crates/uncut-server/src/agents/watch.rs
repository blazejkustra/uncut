use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use uncut_protocol::Payload;
use uncut_protocol::agent::{AgentState, AgentStateChange, AgentTurn};

use crate::service::{Events, Listener};

/// One listener's stream of states, each with only the turns that this listener hasn't got.
pub(super) struct Watch {
    states: Listener<Option<AgentState>>,
    sent: Mutex<Sent>,
}

#[derive(Default)]
struct Sent {
    folder: Option<String>,
    turns: HashMap<String, AgentTurn>,
}

impl Watch {
    pub fn new(states: Listener<Option<AgentState>>) -> Self {
        Self {
            states,
            sent: Mutex::default(),
        }
    }
}

impl Events for Watch {
    fn oldest(&self) -> Option<u64> {
        self.states.oldest()
    }

    fn take(&self) -> Option<Payload> {
        let state = self.states.next()?;
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        Some(Box::new(sent.change(state)))
    }
}

impl Sent {
    fn change(&mut self, state: Option<AgentState>) -> Option<AgentStateChange> {
        let folder = state.as_ref().map(|state| state.dir.clone());
        if self.folder != folder {
            self.turns.clear();
            self.folder = folder;
        }
        let mut state = state?;
        let all = std::mem::take(&mut state.turns);
        let turn_ids = all.iter().map(|it| it.turn.id.clone()).collect();
        let is_news = |it: &&AgentTurn| {
            self.turns
                .get(&it.turn.id)
                .is_none_or(|sent| !is_same(sent, it))
        };
        state.turns = all.iter().filter(is_news).cloned().collect();
        self.turns = all.into_iter().map(|it| (it.turn.id.clone(), it)).collect();
        Some(AgentStateChange { state, turn_ids })
    }
}

fn is_same(one: &AgentTurn, other: &AgentTurn) -> bool {
    let is_same_turn = Arc::ptr_eq(&one.turn, &other.turn) || one.turn == other.turn;
    is_same_turn && one.undo == other.undo
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn state(folder: &str, turns: &[(&str, &str)]) -> Option<AgentState> {
        let turn = |(id, text): &(&str, &str)| {
            json!({
                "id": id, "provider": "Claude Code", "prompt": text, "status": "done",
                "startedAt": "2026-12-26T10:00:00.000Z", "items": [], "edits": [],
                "undo": { "state": "none" },
            })
        };
        let turns: Vec<Value> = turns.iter().map(turn).collect();
        let state = json!({
            "dir": folder, "provider": "Claude Code", "running": null, "turns": turns,
        });
        serde_json::from_value(state).unwrap()
    }

    fn news(sent: &mut Sent, state: Option<AgentState>) -> (Vec<String>, Vec<String>) {
        let change = sent.change(state).unwrap();
        let turns = change.state.turns.iter().map(|it| it.turn.id.clone());
        (turns.collect(), change.turn_ids)
    }

    #[test]
    fn only_turns_that_changed_are_sent_again() {
        let mut sent = Sent::default();
        let both = ["a".to_string(), "b".to_string()];
        let first = state("/one", &[("a", "x"), ("b", "y")]);
        assert_eq!(
            news(&mut sent, first.clone()),
            (both.to_vec(), both.to_vec())
        );
        assert_eq!(news(&mut sent, first.clone()), (vec![], both.to_vec()));
        let changed = state("/one", &[("a", "x"), ("b", "z")]);
        assert_eq!(
            news(&mut sent, changed),
            (vec!["b".to_string()], both.to_vec())
        );
        let mut undone = first.clone();
        undone.as_mut().unwrap().turns[0].undo.reason = Some("why".to_string());
        assert_eq!(news(&mut sent, undone), (both.to_vec(), both.to_vec()));
    }

    #[test]
    fn another_project_starts_again() {
        let mut sent = Sent::default();
        let turns = [("a", "x")];
        news(&mut sent, state("/one", &turns));
        assert_eq!(news(&mut sent, state("/two", &turns)).0, ["a"]);
        assert_eq!(sent.change(None), None);
        assert_eq!(news(&mut sent, state("/two", &turns)).0, ["a"]);
    }
}
