//! An agent that isn't Uncut's, like Claude Code in a terminal, at work in the open project. It has
//! no program here: its calls work in a turn of an agent of its own, which the first of them
//! begins and which ends when none has come for a while.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;
use uncut_protocol::agent::{AgentFocus, NewAgent, Turn, TurnStatus};
use uncut_store::iso_now;
use uncut_store::session::OwnEdits;

use super::alarms::Alarm;
use super::asks::Cards;
use super::end::Ended;
use super::member::{Held, Running};
use super::send::new_turn_id;
use super::tools::ToolCaller;
use super::{Agents, Loaded, Team};
use crate::cursor::Call;
use crate::hosts::on_project;
use crate::message::directions::EXTERNAL_PROMPT;
use crate::permissions::Access;
use crate::session::SessionId;
use crate::session::writing::{end_step, short_name, step};
use crate::tools::{self, Arguments, ToolAnswer, ToolPart};

/// Sessions are counted from one.
pub(super) const OUTSIDE: SessionId = 0;
const NAME: &str = "Outside agent";
const NO_PROJECT: &str = "No project is open in Uncut. Call project_open with a footage folder or a .uncut project, or ask the user to open one, then try again.";
const STOPPED: &str = "The user pressed Stop in Uncut. Stop working and ask them what to do next.";
const OPENED: &str = "The project was opened";
const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(10);
const CLOSING: &str = "Uncut is closing.";

#[derive(Debug, Default)]
pub(super) struct Outside {
    turn: Option<AtWork>,
    /// The next call is told, once.
    was_stopped: bool,
    worked: HashMap<PathBuf, Worked>,
}

/// The edits of the open project that the client of a call made before, and in the call.
#[derive(Debug, Default)]
pub(super) struct OfClient {
    earlier: HashSet<i64>,
    added: Mutex<Vec<i64>>,
}

pub struct OutsideAnswer {
    pub answer: ToolAnswer,
    /// The revisions of the open project that the call made.
    pub edits: Vec<i64>,
}

impl OutsideAnswer {
    pub fn refused(why: impl Into<String>) -> Self {
        Self {
            answer: ToolAnswer::refused(why),
            edits: Vec::new(),
        }
    }
}

/// What outside agents did in a project, also in its earlier openings.
#[derive(Debug, Default)]
struct Worked {
    turns: Vec<String>,
    /// What they knew when the project was closed.
    left: Option<Left>,
}

#[derive(Debug)]
struct Left {
    revision: i64,
    settled_since: i64,
    seen_to: i64,
    given: HashSet<i64>,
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
        let mut offered = self.offered_tools().await;
        offered.extend(tools::listed_outside());
        if matches!(self.shared.options.cards, Cards::Nowhere(_)) {
            tools::without_window(&mut offered);
        }
        offered
    }

    /// Runs a tool for an outside agent, which has to ask the user before big changes. Its work
    /// ends when nobody waits for the answer any more. `earlier`: the revisions of the open project
    /// that this client made.
    pub async fn call_from_outside(
        &self,
        name: &str,
        arguments: Arguments,
        earlier: HashSet<i64>,
    ) -> OutsideAnswer {
        let name = short_name(name).to_string();
        let (tool, input) = (name.clone(), Value::Object(arguments.clone()));
        let begun = self.wait_for(move |team| team.begin_outside_call(&tool, &input));
        let begun = match begun.await {
            None => return OutsideAnswer::refused(CLOSING),
            Some(Err(why)) => return OutsideAnswer::refused(why),
            Some(Ok(begun)) => begun,
        };
        let ending = CallEnd {
            agents: self.clone(),
            turn: begun.turn,
            step: begun.step,
            ended: None,
        };
        let of_client = Arc::new(OfClient {
            earlier,
            ..OfClient::default()
        });
        let caller = begun.caller.of_client(&of_client);
        let until_answered = caller.work().clone().drop_guard();
        let answer = caller.work_on(&name, arguments).await;
        until_answered.disarm();
        ending.with(&answer);
        let edits = std::mem::take(&mut *of_client.added());
        OutsideAnswer { answer, edits }
    }
}

impl OfClient {
    fn added(&self) -> MutexGuard<'_, Vec<i64>> {
        self.added.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, revision: i64) {
        self.added().push(revision);
    }
}

impl ToolCaller {
    /// The edits that count as the outside agent's own.
    pub(crate) fn own_edits(&self) -> OwnEdits {
        let earlier = self.of_client.as_ref().map(|it| it.earlier.clone());
        OwnEdits {
            agent: self.agent().to_string(),
            revisions: earlier.unwrap_or_default(),
        }
    }
}

impl Agents {
    /// Whether the turn is open that calls from outside work in.
    pub async fn is_outside_at_work(&self) -> bool {
        let is_at_work = self.wait_for(|team| team.is_outside_at_work());
        is_at_work.await.unwrap_or_default()
    }

    /// Ends that turn now, and waits until it is tidied up and saved.
    pub async fn end_outside_work(&self) {
        self.tell(Team::end_outside_turn).await;
        while self.is_outside_at_work().await {
            tokio::time::sleep(LOOKS_AGAIN_AFTER).await;
        }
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
        self.loaded.as_ref().ok_or(NO_PROJECT)?;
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
        let Some(view) = self.loaded.as_ref().map(|loaded| &loaded.view) else {
            return;
        };
        let revision = view.revision;
        let worked = self.outside.worked.entry(view.folder.clone());
        let worked = worked.or_default();
        let id = new_turn_id();
        let earlier = worked.turns.clone();
        worked.turns.push(id.clone());
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        let spent = member.turns.iter().map(|held| &held.turn);
        let spent = spent.filter(|turn| earlier.contains(&turn.id));
        let spent_before = spent.filter_map(|turn| turn.spend).sum();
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

    fn is_outside_at_work(&self) -> bool {
        let mut members = self.loaded.iter().flat_map(|loaded| &loaded.members);
        members.any(|member| {
            let running = member.running.as_ref();
            running.is_some_and(|running| running.session == OUTSIDE)
        })
    }

    pub(super) fn end_outside_turn(&mut self) {
        let Some(at_work) = self.outside.turn.take() else {
            return;
        };
        if self.is_open_to(&at_work.agent, &at_work.turn) {
            self.tidy_up(&at_work.agent, None);
        }
    }

    /// Keeps what the outside agent knows of a project that closes.
    pub(super) fn note_left(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let known = loaded
            .members
            .iter()
            .find(|member| member.info.name == NAME);
        let worked = self.outside.worked.get_mut(&loaded.view.folder);
        if let (Some(member), Some(worked)) = (known, worked) {
            worked.left = Some(Left {
                revision: loaded.view.revision,
                settled_since: loaded.facts.settled_since,
                seen_to: member.seen_to,
                given: member.given.clone(),
            });
        }
    }

    /// Opening a project again is no news to the outside agent when nobody changed it meanwhile.
    pub(super) fn recall_left(&mut self, loaded: &mut Loaded) {
        let worked = self.outside.worked.get_mut(&loaded.view.folder);
        let left = worked.and_then(|worked| worked.left.take());
        let is_same = |left: &Left| left.revision == loaded.view.revision;
        let Some(left) = left.filter(is_same) else {
            return;
        };
        let since = left.settled_since;
        let desk = &*self.shared.hosts.desk;
        on_project(desk, loaded.view.opening, move |session| {
            session.resume(since, Some(OPENED));
        });
        loaded.facts.settled_since = since;
        let mut members = loaded.members.iter_mut();
        if let Some(member) = members.find(|member| member.info.name == NAME) {
            member.seen_to = left.seen_to;
            member.given = left.given;
        }
    }

    pub(super) fn outside_was_stopped(&mut self, agent: &str) {
        self.outside.was_stopped = true;
        self.outside.turn = None;
        self.alarms.cancel(&Alarm::Outside);
        self.finish(agent, Ended::with(TurnStatus::Cancelled));
    }
}
