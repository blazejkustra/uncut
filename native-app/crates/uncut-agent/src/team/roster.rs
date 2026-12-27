//! The agents of a project: another one, one less, a new chat, and the plan they share.

use std::sync::Arc;

use uncut_protocol::agent::{
    AgentInfo, AgentPlan, NewAgent, PlanChange, ThreadStarted, WhichAgent,
};
use uncut_protocol::{Answer, Refusal};
use uncut_store::iso_now;

use super::member::{Member, Rights, Told};
use super::publish::info_of;
use super::{Agents, Team};
use crate::hosts::on_project;
use crate::roster::{self, COLOURS, SavedAgent};
use crate::{plan, refusals};

const LONGEST_NAME: usize = 40;

impl Agents {
    pub fn create(&self, new: NewAgent) -> Answer<AgentInfo> {
        self.ask(move |team| team.create(&new))
    }

    /// Takes an agent out of the project. Its turns stay in the history.
    pub fn archive(&self, agent: String) -> Answer<()> {
        self.ask(move |team| team.archive(&agent))
    }

    /// The next message begins another conversation.
    pub fn new_thread(&self, which: WhichAgent) -> Answer<ThreadStarted> {
        self.ask(move |team| team.new_thread(which.agent_id.as_deref()))
    }

    /// The user's own changes to the brief, the storyboard and the critic's findings.
    pub fn save_plan(&self, change: PlanChange) -> Answer<AgentPlan> {
        self.ask(move |team| team.save_plan(change))
    }
}

impl Team {
    /// None: the first agent.
    pub(super) fn find_agent(&mut self, agent: Option<&str>) -> Result<String, Refusal> {
        self.look();
        let loaded = self.loaded.as_ref().ok_or_else(refusals::no_project)?;
        let mut members = loaded.members.iter();
        let found = match agent {
            Some(agent) => members.find(|member| member.info.id == agent),
            None => members.next(),
        };
        found
            .map(|member| member.info.id.clone())
            .ok_or_else(refusals::no_agent)
    }

    pub(super) fn create(&mut self, new: &NewAgent) -> Result<AgentInfo, Refusal> {
        self.look();
        let loaded = self.loaded.as_ref().ok_or_else(refusals::no_project)?;
        if loaded.members.len() >= COLOURS.len() {
            let most = COLOURS.len();
            return Err(refusals::failed(format!(
                "A project has at most {most} agents. Close one first."
            )));
        }
        let names: Vec<_> = loaded
            .members
            .iter()
            .map(|it| it.info.name.as_str())
            .collect();
        let colours: Vec<_> = loaded
            .members
            .iter()
            .map(|it| it.info.colour.as_str())
            .collect();
        let wanted = new.name.as_deref().map(uncut_compat::text::trim);
        let wanted = wanted.map(|name| crate::js::head(name, LONGEST_NAME));
        let wanted = wanted.as_deref().filter(|name| !name.is_empty());
        let id = uuid::Uuid::new_v4().simple().to_string();
        let info = SavedAgent {
            id: format!("ag-{}", &id[..6]),
            name: roster::free_name(wanted, new.focus, &names),
            focus: new.focus,
            colour: roster::free_colour(&colours).to_string(),
            created_at: iso_now(),
            archived_at: None,
        };
        let revision = loaded.view.revision;
        let saved = info.clone();
        self.change_list(move |agents| agents.push(saved))?;
        let member = Member::new(info, revision);
        let shown = info_of(&member);
        if let Some(loaded) = &mut self.loaded {
            loaded.members.push(member);
        }
        self.publish();
        Ok(shown)
    }

    fn archive(&mut self, agent: &str) -> Result<(), Refusal> {
        let agent = self.find_agent(Some(agent))?;
        let members = self
            .loaded
            .as_ref()
            .map_or(0, |loaded| loaded.members.len());
        if members <= 1 {
            return Err(refusals::failed("A project keeps at least one agent."));
        }
        if let Some(member) = self.member(&agent).filter(|member| member.is_busy()) {
            let message = format!("Stop {} before closing it.", member.info.name);
            return Err(refusals::busy(message));
        }
        let archived = agent.clone();
        self.change_list(move |agents| {
            if let Some(agent) = agents.iter_mut().find(|agent| agent.id == archived) {
                agent.archived_at = Some(iso_now());
            }
        })?;
        if let Some(session) = self.member(&agent).and_then(|member| member.session) {
            self.close(session, false);
        }
        if let Some(loaded) = &mut self.loaded {
            loaded.members.retain(|member| member.info.id != agent);
        }
        self.publish();
        Ok(())
    }

    fn change_list(
        &self,
        change: impl FnOnce(&mut Vec<SavedAgent>) + Send + 'static,
    ) -> Result<(), Refusal> {
        let loaded = self.loaded.as_ref().ok_or_else(refusals::no_project)?;
        let desk = &*self.shared.hosts.desk;
        let saved = on_project(desk, loaded.view.opening, move |session| {
            let history = session.storage_mut().history_mut();
            let mut agents = roster::read(history.agent_list());
            change(&mut agents);
            history.save_agent_list(&roster::write(&agents))
        });
        let saved = saved.ok_or_else(refusals::project_was_closed)?;
        saved.map_err(|error| {
            refusals::failed(format!("Couldn't save the project's agents: {error}"))
        })
    }

    /// What the user allowed for the chat goes with it. Changes the agent has to be told stay.
    fn new_thread(&mut self, agent: Option<&str>) -> Result<ThreadStarted, Refusal> {
        let agent = self.find_agent(agent)?;
        self.refuse_new_chat_if_busy(&agent)?;
        if let Some(session) = self.member(&agent).and_then(|member| member.session) {
            self.close(session, false);
        }
        let thread_start = iso_now();
        if let Some(member) = self.member_mut(&agent) {
            member.conversation = None;
            member.context = None;
            member.note_chat_of_old_turns();
            member.thread_start = Some(thread_start.clone());
            member.rights = Rights::default();
            member.told = Told::default();
        }
        self.save(&agent);
        self.publish();
        Ok(ThreadStarted { thread_start })
    }

    fn save_plan(&mut self, change: PlanChange) -> Result<AgentPlan, Refusal> {
        self.look();
        let folder = self.folder().ok_or_else(refusals::no_project)?;
        let (brief, storyboard) = (change.brief.is_some(), change.storyboard.is_some());
        plan::save(&folder, change)
            .map_err(|error| refusals::failed(format!("Couldn't save the plan: {error}")))?;
        let saved = plan::load(&folder);
        if let Some(loaded) = &mut self.loaded {
            loaded.plan = Arc::new(saved.clone());
            let members = loaded.members.iter_mut();
            for running in members.filter_map(|member| member.running.as_mut()) {
                running.plan_news.brief |= brief;
                running.plan_news.storyboard |= storyboard;
            }
        }
        self.publish();
        Ok(saved)
    }
}
