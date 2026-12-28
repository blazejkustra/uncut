//! The plan of a film, which the agents and the user both change. All of its files are written here, one
//! change after the other.

use std::sync::Arc;

use uncut_protocol::agent::{AgentPlan, Brief, PlanChange, Storyboard, Turn};
use uncut_protocol::{Answer, Refusal};

use super::member::Running;
use super::tools::ToolCaller;
use super::{Agents, Team};
use crate::message::plan::changed_by_user;
use crate::{plan, refusals};

/// How often the user changed each part while a turn ran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PlanChanges {
    pub brief: u32,
    pub storyboard: u32,
}

/// What an agent plans.
#[derive(Debug)]
pub enum PlanPart {
    Brief(Brief),
    Storyboard(Storyboard),
}

pub enum PlanSaved {
    Saved(Arc<AgentPlan>),
    /// The user changed this part after the agent last heard of it, so theirs stays.
    ChangedByUser,
    Failed(String),
}

impl Agents {
    /// The user's own changes to the brief, the storyboard and the critic's findings.
    pub fn save_plan(&self, change: PlanChange) -> Answer<AgentPlan> {
        self.ask(move |team| team.save_plan(change))
    }
}

impl Running {
    /// Whether the user changed the shots since `known`. The next answer then tells it, also when
    /// another call was told meanwhile.
    fn has_newer_storyboard(&mut self, known: PlanChanges) -> bool {
        let is_newer = self.plan_changes.storyboard != known.storyboard;
        if is_newer {
            self.told_changes.storyboard = known.storyboard;
        }
        is_newer
    }

    fn has_newer_brief(&mut self, known: PlanChanges) -> bool {
        let is_newer = self.plan_changes.brief != known.brief;
        if is_newer {
            self.told_changes.brief = known.brief;
        }
        is_newer
    }
}

impl ToolCaller {
    pub async fn has_newer_storyboard(&self) -> bool {
        let known = self.known_changes;
        let is_newer = self.with_running(move |running| running.has_newer_storyboard(known));
        is_newer.await.unwrap_or_default()
    }

    /// Saves a part of the plan, and shows the plan as it then is.
    pub async fn save_plan(&self, part: PlanPart) -> PlanSaved {
        let known = self.known_changes;
        let saved = self.with_turn(move |team, agent| team.save_part(agent, known, part));
        let stopped = || PlanSaved::Failed("The turn was stopped.".to_string());
        saved.await.unwrap_or_else(stopped)
    }

    /// The plan of the film as it is on disk, and the turns of the chat.
    pub async fn renew_plan(&self) -> (Arc<AgentPlan>, Vec<Arc<Turn>>) {
        let copy = self.copy.clone();
        let renewed = self.with_turn(move |team, agent| {
            let member = team.member(agent);
            let turns = member.map(|member| member.turns.iter().map(|held| Arc::clone(&held.turn)));
            let turns = turns.map(Iterator::collect).unwrap_or_default();
            let plan = match copy {
                Some(copy) => Arc::new(plan::load(&copy.folder)),
                None => team.read_plan(),
            };
            (plan, turns)
        });
        renewed.await.unwrap_or_default()
    }
}

impl Team {
    /// Takes the plan as it is on disk.
    pub(super) fn read_plan(&mut self) -> Arc<AgentPlan> {
        let Some(loaded) = &mut self.loaded else {
            return Arc::default();
        };
        loaded.plan = Arc::new(plan::load(&loaded.view.folder));
        Arc::clone(&loaded.plan)
    }

    fn save_plan(&mut self, change: PlanChange) -> Result<AgentPlan, Refusal> {
        self.look();
        let folder = self.folder().ok_or_else(refusals::no_project)?;
        let (brief, storyboard) = (change.brief.is_some(), change.storyboard.is_some());
        plan::save(&folder, change)
            .map_err(|error| refusals::failed(format!("Couldn't save the plan: {error}")))?;
        let saved = self.read_plan();
        let members = self.loaded.iter_mut().flat_map(|it| &mut it.members);
        for running in members.filter_map(|member| member.running.as_mut()) {
            running.plan_changes.brief += u32::from(brief);
            running.plan_changes.storyboard += u32::from(storyboard);
        }
        self.publish();
        Ok(Arc::unwrap_or_clone(saved))
    }

    fn save_part(&mut self, agent: &str, known: PlanChanges, part: PlanPart) -> PlanSaved {
        let folder = self.folder();
        let running = self
            .member_mut(agent)
            .and_then(|member| member.running.as_mut());
        let (Some(folder), Some(running)) = (folder, running) else {
            return PlanSaved::Failed("The project was closed.".to_string());
        };
        let is_newer = match &part {
            PlanPart::Brief(_) => running.has_newer_brief(known),
            PlanPart::Storyboard(_) => running.has_newer_storyboard(known),
        };
        if is_newer {
            return PlanSaved::ChangedByUser;
        }
        running.work_done.has_planned = true;
        let saved = match part {
            PlanPart::Brief(brief) => plan::save_brief(&folder, brief),
            PlanPart::Storyboard(storyboard) => plan::save_storyboard(&folder, storyboard),
        };
        if let Err(error) = saved {
            return PlanSaved::Failed(error.to_string());
        }
        let saved = self.read_plan();
        self.publish();
        PlanSaved::Saved(saved)
    }

    /// What the user changed in the plan and the agent doesn't know yet, in words.
    pub(super) fn take_plan_news(&mut self, agent: &str) -> Option<String> {
        let plan = self.loaded.as_ref()?.plan.clone();
        let running = self.member_mut(agent)?.running.as_mut()?;
        let (now, told) = (running.plan_changes, running.told_changes);
        running.told_changes = now;
        let is_new = (now.brief != told.brief, now.storyboard != told.storyboard);
        changed_by_user(&plan, is_new.0, is_new.1)
    }
}
