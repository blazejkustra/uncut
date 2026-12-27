//! An agent that isn't Uncut's, like Claude Code in a terminal, at work in the open project. It has
//! no program here: its calls work in a turn of an agent of its own, which the first of them
//! begins and which ends when none has come for a while.

use serde_json::Value;
use uncut_protocol::agent::{AgentFocus, NewAgent, Turn, TurnStatus};
use uncut_store::iso_now;

use super::alarms::Alarm;
use super::end::Ended;
use super::member::{Held, Running};
use super::send::new_turn_id;
use super::tools::ToolCaller;
use super::{Agents, Team};
use crate::cursor::Call;
use crate::message::directions::EXTERNAL_PROMPT;
use crate::permissions::Access;
use crate::session::SessionId;
use crate::session::writing::{end_step, short_name, step};
use crate::tools::{Arguments, ToolAnswer, ToolPart};

/// Sessions are counted from one.
pub(super) const OUTSIDE: SessionId = 0;
const NAME: &str = "Outside agent";
const NO_PROJECT: &str = "No project is open in Uncut. Call project_open with a footage folder or a .uncut project, or ask the user to open one, then try again.";
const STOPPED: &str = "The user pressed Stop in Uncut. Stop working and ask them what to do next.";
const CLOSING: &str = "Uncut is closing.";

#[derive(Debug, Default)]
pub(super) struct Outside {
    turn: Option<AtWork>,
    /// The next call is told, once.
    was_stopped: bool,
    /// Of the opening of the project they worked in.
    turns: Vec<String>,
    opening: u64,
}

#[derive(Debug)]
struct AtWork {
    agent: String,
    turn: String,
    calls: usize,
}

struct Begun {
    caller: ToolCaller,
    turn: String,
    step: usize,
}

impl Agents {
    /// The tools an outside agent may call in a project.
    pub async fn outside_tools(&self) -> Vec<Value> {
        self.offered_tools().await
    }

    /// Runs a tool for an outside agent, which has to ask the user before big changes.
    pub async fn call_from_outside(&self, name: &str, arguments: Arguments) -> ToolAnswer {
        let name = short_name(name).to_string();
        let (tool, input) = (name.clone(), Value::Object(arguments.clone()));
        let begun = self.wait_for(move |team| team.begin_outside_call(&tool, &input));
        let begun = match begun.await {
            None => return ToolAnswer::refused(CLOSING),
            Some(Err(why)) => return ToolAnswer::refused(why),
            Some(Ok(begun)) => begun,
        };
        let ending = CallEnd {
            agents: self.clone(),
            turn: begun.turn,
            step: begun.step,
            ended: None,
        };
        let answer = begun.caller.work_on(&name, arguments).await;
        ending.with(&answer);
        answer
    }
}

/// Ends the step of a call, also of one that nobody waits for any more.
struct CallEnd {
    agents: Agents,
    turn: String,
    step: usize,
    ended: Option<(String, bool)>,
}

impl CallEnd {
    fn with(mut self, answer: &ToolAnswer) {
        let said = answer.parts.iter().find_map(|part| match part {
            ToolPart::Text(text) => Some(text.clone()),
            _ => None,
        });
        self.ended = Some((said.unwrap_or_default(), answer.is_error));
    }
}

impl Drop for CallEnd {
    fn drop(&mut self) {
        let (turn, step) = (std::mem::take(&mut self.turn), self.step);
        let gone = || ("The outside agent didn't wait for it.".to_string(), true);
        let (said, has_failed) = self.ended.take().unwrap_or_else(gone);
        let agents = self.agents.clone();
        self.agents.shared.runtime.spawn(async move {
            let end = move |team: &mut Team| team.end_outside_call(&turn, step, &said, has_failed);
            agents.tell(end).await;
        });
    }
}

impl Team {
    fn begin_outside_call(&mut self, tool: &str, input: &Value) -> Result<Begun, String> {
        self.look();
        let agent = self.outside_turn()?;
        self.alarms.cancel(&Alarm::Outside);
        let caller = self.caller_of(&agent).ok_or(NO_PROJECT)?;
        let words = self.words();
        let label = words.doing(tool, input);
        let member = self.member_mut(&agent).ok_or(NO_PROJECT)?;
        let step = member.change_running(|running, turn| {
            let place = turn.items.len();
            turn.items.push(step(tool, input, &words));
            let call = Call {
                id: &format!("external:{place}"),
                step: place,
                tool,
                input,
                label,
            };
            running.trail.follow(call, words.project.as_ref());
            place
        });
        let step = step.ok_or(NO_PROJECT)?;
        let turn = caller.turn().to_string();
        if let Some(at_work) = &mut self.outside.turn {
            at_work.calls += 1;
        }
        self.publish();
        Ok(Begun { caller, turn, step })
    }

    /// The agent whose turn is open for calls from outside, or why there can't be one.
    fn outside_turn(&mut self) -> Result<String, String> {
        let opening = self.loaded.as_ref().ok_or(NO_PROJECT)?.view.opening;
        if let Some(at_work) = &self.outside.turn
            && self.is_open_to(&at_work.agent, &at_work.turn)
        {
            return Ok(at_work.agent.clone());
        }
        self.outside.turn = None;
        if std::mem::take(&mut self.outside.was_stopped) {
            return Err(STOPPED.to_string());
        }
        let agent = self.outside_agent()?;
        if self.member(&agent).is_some_and(|member| member.is_busy()) {
            return Err(format!(
                "{NAME} is working on a message the user sent it in Uncut. Try again when it has finished."
            ));
        }
        if self.outside.opening != opening {
            self.outside.opening = opening;
            self.outside.turns.clear();
        }
        self.open_outside_turn(&agent);
        Ok(agent)
    }

    fn outside_agent(&mut self) -> Result<String, String> {
        let members = self.loaded.iter().flat_map(|loaded| &loaded.members);
        let known = members
            .map(|member| &member.info)
            .find(|info| info.name == NAME);
        if let Some(known) = known {
            return Ok(known.id.clone());
        }
        let created = self.create(&NewAgent {
            focus: AgentFocus::General,
            name: Some(NAME.to_string()),
        });
        created
            .map(|agent| agent.id)
            .map_err(|refusal| refusal.message)
    }

    fn open_outside_turn(&mut self, agent: &str) {
        let revision = self
            .loaded
            .as_ref()
            .map_or(0, |loaded| loaded.view.revision);
        let earlier = self.outside.turns.clone();
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        let spent = member.turns.iter().map(|held| &held.turn);
        let spent = spent.filter(|turn| earlier.contains(&turn.id));
        let spent_before = spent.filter_map(|turn| turn.spend).sum();
        let id = new_turn_id();
        let turn = Turn {
            agent_id: Some(agent.to_string()),
            thread_start: member.thread_start.clone(),
            ..Turn::begun(id.clone(), EXTERNAL_PROMPT.to_string(), iso_now())
        };
        member.turns.push(Held::new(turn, revision));
        member.running = Some(Running {
            message: EXTERNAL_PROMPT.to_string(),
            note_revision: revision,
            spent_before,
            ..Running::new(id.clone(), OUTSIDE, Access::Ask)
        });
        self.outside.turns.push(id.clone());
        self.outside.turn = Some(AtWork {
            agent: agent.to_string(),
            turn: id,
            calls: 0,
        });
        self.save(agent);
    }

    fn end_outside_call(&mut self, turn: &str, step: usize, said: &str, has_failed: bool) {
        let Some(at_work) = self.outside.turn.as_mut().filter(|it| it.turn == turn) else {
            return;
        };
        at_work.calls = at_work.calls.saturating_sub(1);
        let (agent, is_idle) = (at_work.agent.clone(), at_work.calls == 0);
        if let Some(member) = self.member_mut(&agent) {
            member.change_turn(turn, |turn| {
                let item = turn.items.get_mut(step).filter(|item| item.is_running());
                if let Some(item) = item {
                    end_step(item, said, has_failed);
                }
            });
        }
        if is_idle {
            self.set_alarm(self.shared.times.outside, Alarm::Outside);
        }
        self.save(&agent);
        self.publish();
    }

    pub(super) fn end_outside_turn(&mut self) {
        let Some(at_work) = self.outside.turn.take() else {
            return;
        };
        if self.is_open_to(&at_work.agent, &at_work.turn) {
            self.tidy_up(&at_work.agent, None);
        }
    }

    pub(super) fn outside_was_stopped(&mut self, agent: &str) {
        self.outside.was_stopped = true;
        self.outside.turn = None;
        self.alarms.cancel(&Alarm::Outside);
        self.finish(agent, Ended::with(TurnStatus::Cancelled));
    }
}
