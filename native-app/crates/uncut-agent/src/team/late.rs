//! Edits of a turn that another thread makes: imports and what was generated. They go on to their
//! end when the turn is stopped, and belong to it all the same, so that it can be undone whole.

use std::future::Future;

use uncut_protocol::agent::TurnEdit;

use super::Team;
use super::copies::CopyInWork;
use super::tools::ToolCaller;

impl ToolCaller {
    /// Works on for the turn also when nobody waits any more. None when Uncut is closing.
    pub async fn to_the_end<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Option<T> {
        self.agents.shared.runtime.spawn(work).await.ok()
    }

    /// Works on the agent of the turn, whether or not the turn still runs.
    pub(super) async fn with_any_turn<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Team, &str, &str) -> T + Send + 'static,
    ) -> Option<T> {
        let (agent, turn) = (self.agent().to_string(), self.turn().to_string());
        let agents = &self.agents;
        agents.wait_for(move |team| work(team, &agent, &turn)).await
    }

    /// The agent may edit from a revision that it was shown a part of, unless others changed
    /// something since that it wasn't told of.
    pub(crate) async fn may_edit_from(&self, revision: i64) {
        let copy = self.copy.clone();
        self.with_turn(move |team, agent| {
            let others = team.others(agent, copy.as_ref());
            if others.is_some_and(|others| others.words.is_empty())
                && let Some(member) = team.member_mut(agent)
            {
                member.known(copy.as_ref()).1.insert(revision);
            }
        })
        .await;
    }

    /// Puts an edit on the turn that made it. Answers with what others changed since the agent read
    /// the project, when `tells_others`: the agent has to be told all of it.
    pub(crate) async fn note_edit(&self, edit: TurnEdit, tells_others: bool) -> String {
        let (revision, copy) = (edit.revision, self.copy.clone());
        self.made(revision);
        let words = self.with_any_turn(move |team, agent, turn| {
            let copy = copy.as_ref();
            team.note_late(agent, turn, copy, edit);
            let others = team.others(agent, copy)?;
            let is_known = others.words.is_empty() || tells_others;
            if let Some(member) = team.member_mut(agent)
                && is_known
                && others.given.is_some()
            {
                member.known(copy).1.insert(revision);
            }
            Some(others.words)
        });
        let words = words.await.flatten().unwrap_or_default();
        if tells_others { words } else { String::new() }
    }
}

impl Team {
    fn note_late(&mut self, agent: &str, turn: &str, copy: Option<&CopyInWork>, edit: TurnEdit) {
        let running = self
            .member(agent)
            .and_then(|member| member.running.as_ref());
        if let Some(copy) = copy {
            self.note_copy_edit(agent, turn, copy, edit);
        } else if running.is_some_and(|running| running.turn == turn) {
            self.note_edit(agent, edit);
        } else {
            if let Some(member) = self.member_mut(agent) {
                member.change_turn(turn, |turn| turn.edits.push(edit));
            }
            self.look();
        }
        self.renew_notes();
        self.save(agent);
        self.publish();
    }
}
