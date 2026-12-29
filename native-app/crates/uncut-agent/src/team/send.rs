//! A message of the user, from the moment it is sent until its agent works on it. Several agents
//! prepare theirs at the same time, away from the thread.

use std::path::PathBuf;

use uncut_protocol::agent::{Message, MessageSent, QueuedMessage, SendMessage};
use uncut_protocol::{Answer, Refusal};

use super::prepare::prepare;
use super::{Agents, Team};
use crate::message::is_compact;
use crate::refusals;

const MOST_WORKING: usize = 2;
const WAITS: MessageSent = MessageSent { turn_id: None };

/// A message that an agent will work on.
#[derive(Clone, Debug)]
pub(super) struct Accepted {
    pub agent: String,
    pub opening: u64,
    pub folder: PathBuf,
    pub turn: String,
    /// The prompt has no spaces around it.
    pub message: Message,
    pub is_compact: bool,
}

enum Begun {
    Waits,
    Starts(Box<Accepted>),
}

impl Agents {
    pub fn send(&self, message: SendMessage) -> Answer<MessageSent> {
        let begun = self.ask(move |team| team.begin(message));
        let agents = self.clone();
        let sent = self.shared.runtime.spawn(async move {
            match begun.await? {
                Begun::Waits => Ok(WAITS),
                Begun::Starts(accepted) => agents.start_accepted(*accepted).await,
            }
        });
        Box::pin(async move { sent.await.unwrap_or_else(|_| Err(refusals::closing())) })
    }

    async fn start_accepted(&self, accepted: Accepted) -> Result<MessageSent, Refusal> {
        let preparing = tokio::spawn(prepare(self.shared.clone(), accepted.clone()));
        let failed = |_| Err(refusals::failed("Uncut couldn't prepare the message."));
        let prepared = preparing.await.unwrap_or_else(failed);
        let started = self.wait_for(move |team| {
            if let Some(member) = team.member_mut(&accepted.agent) {
                member.is_starting = false;
            }
            team.start_turn(accepted, prepared?)
        });
        let turn_id = started.await.unwrap_or_else(|| Err(refusals::closing()))?;
        Ok(MessageSent {
            turn_id: Some(turn_id),
        })
    }
}

impl Team {
    fn begin(&mut self, send: SendMessage) -> Result<Begun, Refusal> {
        let agent = self.find_agent(send.message.agent_id.as_deref())?;
        let is_empty = uncut_compat::text::trim(&send.message.prompt).is_empty();
        if send.queue && (is_empty || self.is_busy(&agent)) {
            let queued = QueuedMessage {
                message: send.message,
                problem: None,
            };
            self.queue(&agent, (!is_empty).then_some(queued));
            return Ok(Begun::Waits);
        }
        if let Some(why) = self.why_not_now(&agent) {
            return Err(refusals::busy(why));
        }
        let mut message = send.message;
        message.prompt = uncut_compat::text::trim(&message.prompt).to_string();
        let accepted = self.accept(&agent, message)?;
        if let Some(member) = self.member_mut(&agent) {
            member.is_starting = true;
        }
        Ok(Begun::Starts(Box::new(accepted)))
    }

    fn is_busy(&self, agent: &str) -> bool {
        self.member(agent).is_some_and(|member| member.is_busy())
    }

    fn queue(&mut self, agent: &str, queued: Option<QueuedMessage>) {
        if let Some(member) = self.member_mut(agent) {
            member.set_queued(queued);
        }
        self.save(agent);
        self.publish();
    }

    fn why_not_now(&self, agent: &str) -> Option<String> {
        let members = &self.loaded.as_ref()?.members;
        let working: Vec<_> = members.iter().filter(|member| member.is_busy()).collect();
        if let Some(member) = working.iter().find(|member| member.info.id == agent) {
            return Some(format!(
                "{} is still working on the last message.",
                member.info.name
            ));
        }
        if working.len() < MOST_WORKING {
            return None;
        }
        let names: Vec<_> = working
            .iter()
            .map(|member| member.info.name.as_str())
            .collect();
        Some(format!(
            "{} are working already: at most {MOST_WORKING} agents work at once. Wait for one to finish, or stop one, then send again.",
            names.join(" and ")
        ))
    }

    fn accept(&self, agent: &str, message: Message) -> Result<Accepted, Refusal> {
        let loaded = self.loaded.as_ref().ok_or_else(refusals::no_project)?;
        let member = self.member(agent).ok_or_else(refusals::no_agent)?;
        if let Some(error) = &member.unreadable {
            return Err(refusals::failed(format!(
                "Can't read this project's agent history (agent/turns.json): {error}. Fix the file's permissions, then open the project again."
            )));
        }
        if message.prompt.is_empty() {
            return Err(refusals::failed("Write what you'd like the agent to do."));
        }
        let is_compact = is_compact(&message.prompt);
        if is_compact && member.conversation.is_none() && member.session.is_none() {
            return Err(refusals::failed("There's no conversation to compact yet."));
        }
        Ok(Accepted {
            agent: agent.to_string(),
            opening: loaded.view.opening,
            folder: loaded.view.folder.clone(),
            turn: new_turn_id(),
            message,
            is_compact,
        })
    }

    /// The message that waited goes out. When it can't, it waits on and says why.
    pub(super) fn send_queued(&mut self, agent: &str) {
        let queued = self.member_mut(agent).and_then(|member| {
            let queued = member.queued.clone().filter(|_| !member.waits_for_user)?;
            member.set_queued(None);
            Some(queued.message)
        });
        let Some(message) = queued else {
            return;
        };
        self.save(agent);
        self.publish();
        let (agents, agent) = (self.agents.clone(), agent.to_string());
        self.shared.runtime.spawn(async move {
            let sent = SendMessage {
                message: Message {
                    agent_id: Some(agent.clone()),
                    ..message.clone()
                },
                queue: false,
            };
            let Err(refusal) = agents.send(sent).await else {
                return;
            };
            let keep = move |team: &mut Team| {
                let is_free = team
                    .member(&agent)
                    .is_some_and(|member| member.queued.is_none());
                if is_free {
                    let problem = Some(refusal.message);
                    team.queue(&agent, Some(QueuedMessage { message, problem }));
                }
            };
            agents.tell(keep).await;
        });
    }
}

/// Later ones sort after earlier ones.
pub(super) fn new_turn_id() -> String {
    let mut left = super::end::now_ms() as u64;
    let mut digits = Vec::new();
    while left > 0 {
        digits.extend(char::from_digit((left % 36) as u32, 36));
        left /= 36;
    }
    let time: String = digits.iter().rev().collect();
    let random = uuid::Uuid::new_v4().simple().to_string();
    format!("turn-{time}-{}", &random[..6])
}
