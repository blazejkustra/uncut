//! The user stops a turn.

use uncut_protocol::Answer;
use uncut_protocol::agent::WhichAgent;

use super::alarms::Alarm;
use super::outside::OUTSIDE;
use super::{Agents, Team};

impl Agents {
    /// Nothing happens when there is no such agent or it has no turn.
    pub fn cancel(&self, which: WhichAgent) -> Answer<()> {
        self.ask(move |team| {
            if let Ok(agent) = team.find_agent(which.agent_id.as_deref()) {
                team.stop_turn(&agent);
            }
            Ok(())
        })
    }
}

impl Team {
    /// Its tools stop now. The turn ends when the agent's program says so, or without its word
    /// when it takes too long.
    fn stop_turn(&mut self, agent: &str) {
        let running = self
            .member_mut(agent)
            .and_then(|member| member.running.as_mut());
        let Some(running) = running.filter(|running| !running.is_stopped && !running.is_ending)
        else {
            return;
        };
        running.is_stopped = true;
        running.work.cancel();
        let id = running.session;
        self.drop_cards(agent);
        if id == OUTSIDE {
            return self.outside_was_stopped(agent);
        }
        self.publish();
        let is_asked = match self.sessions.get_mut(&id) {
            None => false,
            Some(session) if session.waiting.is_some() => false,
            Some(session) if session.is_codex() => match session.codex.interrupt() {
                Some(question) => self.say(id, &question),
                None => false,
            },
            Some(_) => self.interrupt_claude(id),
        };
        if is_asked {
            self.set_alarm(self.shared.times.interrupt, Alarm::Interrupt(id));
        } else {
            self.close(id, true);
        }
    }
}
