//! The programs of the agents: what they say, and their end.

use serde_json::{Value, json};
use uncut_protocol::agent::{AgentProvider, TurnStatus};

use super::Team;
use super::alarms::Alarm;
use super::end::Ended;
use crate::session::{Ending, Heard, SessionId};

impl Team {
    pub(super) fn hear(&mut self, session: SessionId, heard: Heard) {
        let provider = self
            .sessions
            .get(&session)
            .map(|session| session.setup.provider);
        match (heard, provider) {
            (_, None) => {}
            (Heard::Ended(ending), Some(_)) => self.ended(session, &ending),
            (Heard::Line(line), Some(provider)) => {
                let Ok(message) = uncut_compat::json::parse(&line) else {
                    return;
                };
                match provider {
                    AgentProvider::Claude => self.on_claude(session, &message),
                    AgentProvider::Codex => self.on_codex(session, &message),
                }
            }
        }
    }

    /// False when the program doesn't take it any more. One that doesn't read is ended.
    pub(super) fn say(&mut self, session: SessionId, message: &Value) -> bool {
        let Some(program) = self.sessions.get(&session).map(|session| &session.program) else {
            return false;
        };
        let is_said = program.say(message);
        if !is_said {
            self.close(session, true);
        }
        is_said
    }

    /// The agent the session works for, and its running turn when the session works on it.
    pub(super) fn worker(&self, session: SessionId) -> Option<(String, Option<String>)> {
        let session = self.sessions.get(&session)?;
        Some((session.agent.clone(), session.turn.clone()))
    }

    /// Lets the program end by itself, or interrupts it. It is killed if it stays.
    pub(super) fn close(&mut self, id: SessionId, is_hard: bool) {
        self.alarms.cancel(&Alarm::Idle(id));
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let agent = session.agent.clone();
        let was_closed = std::mem::replace(&mut session.is_closed, true);
        if is_hard {
            session.program.group().interrupt();
        } else if !was_closed {
            session.program.close_input();
        }
        if let Some(member) = self
            .member_mut(&agent)
            .filter(|member| member.session == Some(id))
        {
            member.session = None;
        }
        if is_hard || !was_closed {
            let times = self.shared.times;
            let patience = if is_hard { times.kill } else { times.graceful };
            self.set_alarm(patience, Alarm::Kill(id));
        }
    }

    pub(super) fn kill(&mut self, id: SessionId) {
        if let Some(session) = self.sessions.get(&id) {
            session.program.group().kill();
        }
    }

    pub(super) fn kill_all(&mut self) {
        for (_, session) in self.sessions.drain() {
            session.program.group().kill();
        }
    }

    pub(super) fn close_idle(&mut self, id: SessionId) {
        if self
            .sessions
            .get(&id)
            .is_some_and(|session| session.turn.is_none())
        {
            self.close(id, false);
        }
    }

    /// Without an answer to the handshake Uncut couldn't be asked for permissions, so the message
    /// doesn't go.
    pub(super) fn give_up_handshake(&mut self, id: SessionId) {
        let Some((agent, turn)) = self.worker(id) else {
            return;
        };
        self.close(id, true);
        let seconds = self.shared.times.handshake.as_secs_f64();
        let seconds = uncut_compat::number::to_text(seconds);
        if turn.is_some() {
            self.finish(
                &agent,
                Ended::failed(format!(
                    "Claude Code didn't answer Uncut within {seconds} seconds, so the message wasn't sent. Update Claude Code, then send it again."
                )),
            );
        }
    }

    fn ended(&mut self, id: SessionId, ending: &Ending) {
        for alarm in [
            Alarm::Idle(id),
            Alarm::Kill(id),
            Alarm::Handshake(id),
            Alarm::Interrupt(id),
        ] {
            self.alarms.cancel(&alarm);
        }
        let Some(mut session) = self.sessions.remove(&id) else {
            return;
        };
        let agent = session.agent.clone();
        let turn = session.turn.take();
        let Some(member) = self.member_mut(&agent) else {
            return;
        };
        if member.session == Some(id) {
            member.session = None;
        }
        let running = member.running.as_ref();
        let Some(running) = running.filter(|running| Some(&running.turn) == turn.as_ref()) else {
            return;
        };
        if running.is_stopped {
            let error = running.stop_reason.clone();
            let ended = Ended::with(TurnStatus::Cancelled);
            return self.finish(&agent, Ended { error, ..ended });
        }
        if let Some(failure) = running.failure.clone() {
            return self.finish(&agent, Ended::failed(failure));
        }
        // The program was leaving when the message came. A new one that leaves too has failed.
        if session.has_worked && !running.is_delivered {
            return self.work_in_new_session(&agent, session.setup);
        }
        if !session.has_started && self.start_again(&session, ending) {
            return;
        }
        let why = if session.is_codex() {
            self.why_codex_ended(&session, ending)
        } else {
            self.why_claude_ended(&session, &agent, ending)
        };
        self.finish(&agent, Ended::failed(why));
    }

    /// Asks Claude Code to stop its turn, with a result as the answer.
    pub(super) fn interrupt_claude(&mut self, session: SessionId) -> bool {
        let request = json!({ "subtype": "interrupt" });
        self.say(session, &control_request("stop", request).1)
    }
}

/// The last lines of what a program wrote to stderr, else how it ended.
pub(super) fn last_words(ending: &Ending) -> String {
    let lines: Vec<_> = ending.errors.trim().lines().collect();
    let last = lines[lines.len().saturating_sub(3)..].join(" ");
    if !last.is_empty() {
        return last;
    }
    match ending.code {
        Some(code) => format!("exit code {code}"),
        None => "it was ended by a signal".to_string(),
    }
}

/// A request to Claude Code itself, with its id.
pub(super) fn control_request(name: &str, request: Value) -> (String, Value) {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let id = format!("{name}-{}", &id[..8]);
    let message = json!({ "type": "control_request", "request_id": id, "request": request });
    (id, message)
}
