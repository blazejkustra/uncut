//! What a chat shows of the agents.

use std::sync::Arc;

use uncut_protocol::agent::{AgentInfo, AgentState, AgentStatus, AgentTurn, Turn};

use super::alarms::Alarm;
use super::member::Member;
use super::save::in_order;
use super::{Loaded, Team};
use crate::message::names::Names;
use crate::session::words::Words;

/// The name of the service that the TypeScript app always gave here.
const PROVIDER: &str = "Claude Code";

impl Team {
    pub(super) fn publish(&mut self) {
        self.alarms.cancel(&Alarm::Publish);
        let state = self.loaded.as_ref().and_then(state_of);
        (self.publisher)(state);
    }

    /// With what else is written in the next moment.
    pub(super) fn publish_soon(&mut self) {
        if !self.alarms.is_set(&Alarm::Publish) {
            self.set_alarm(self.shared.times.publish, Alarm::Publish);
        }
    }

    pub(super) fn words(&mut self) -> Words {
        let home = self.shared.options.environment.home().display().to_string();
        let Some(loaded) = &mut self.loaded else {
            return Words {
                home,
                ..Words::default()
            };
        };
        let project = &loaded.view.project;
        let names = loaded.names.take().filter(|names| names.are_of(project));
        let names = names.unwrap_or_else(|| Arc::new(Names::of(project)));
        loaded.names = Some(Arc::clone(&names));
        Words {
            names: Some(names),
            project: Some(Arc::clone(project)),
            folder: loaded.view.folder.display().to_string(),
            home,
        }
    }
}

fn state_of(loaded: &Loaded) -> Option<AgentState> {
    let agents: Vec<_> = loaded.members.iter().map(info_of).collect();
    let first = agents.first()?.clone();
    let shown = |turn: &Arc<Turn>| {
        let mut members = loaded.members.iter();
        let mut shown = Arc::clone(turn);
        if let Some(aside) = members.find_map(|member| member.aside_from(turn)) {
            Arc::make_mut(&mut shown).items.truncate(aside);
        }
        shown
    };
    let turns = in_order(&loaded.members).map(|held| AgentTurn {
        undo: loaded.facts.state_of(&held.turn),
        turn: shown(&held.turn),
    });
    Some(AgentState {
        dir: loaded.view.folder.display().to_string(),
        agents: Some(agents),
        provider: PROVIDER.to_string(),
        running: first.running,
        turns: turns.collect(),
        ui: loaded
            .members
            .iter()
            .rev()
            .find_map(|member| member.ui.clone()),
        approval: first.approval,
        screen_take: first.screen_take,
        plan: Some(Arc::clone(&loaded.plan)),
        warning: first.warning,
        context: first.context,
        thread_start: first.thread_start,
    })
}

pub(super) fn info_of(member: &Member) -> AgentInfo {
    let info = &member.info;
    let mut cards = member.cards.iter().map(|card| card.shown.clone());
    let approval = cards.next();
    let running = member.running.as_ref();
    let cursor = running.zip(member.running_turn());
    AgentInfo {
        id: info.id.clone(),
        name: info.name.clone(),
        focus: info.focus,
        colour: info.colour.clone(),
        status: match (&approval, running) {
            (Some(_), _) => AgentStatus::Waiting,
            (None, Some(_)) => AgentStatus::Working,
            (None, None) => AgentStatus::Idle,
        },
        running: running.map(|running| running.turn.clone()),
        approvals: cards.collect(),
        approval,
        screen_take: member.take.as_ref().map(|take| take.card.clone()),
        warning: member.warning.clone(),
        context: member.context.clone(),
        thread_start: member.thread_start.clone(),
        cursor: cursor.map(|(running, turn)| running.trail.view(&turn.id, &turn.items)),
        queued: member.queued.clone(),
    }
}
