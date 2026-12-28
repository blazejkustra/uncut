//! Follows the open project: its agents come and go with it.

use std::path::PathBuf;
use std::sync::Arc;

use uncut_protocol::agent::TurnStatus;

use super::end::Ended;
use super::member::{Held, Member};
use super::save::Place;
use super::undo::EditFacts;
use super::{Loaded, Team};
use crate::chat::{Bounds, SavedChat};
use crate::hosts::{ProjectView, on_project};
use crate::plan;
use crate::roster::{self, SavedAgent};

const CLOSED: &str = "Stopped: the project was closed.";
const NEW_CHAT: &str =
    "The saved conversation of this chat can't be continued, so the next message starts a new one.";
const REPLACED: &str = "Stopped: the project was closed or opened again.";

/// What the project keeps of its agents.
struct Kept {
    agents: Vec<(SavedAgent, Result<SavedChat, String>)>,
    facts: EditFacts,
    revision: i64,
}

impl Team {
    /// Sees the project as it is now.
    pub(super) fn look(&mut self) {
        let view = self.shared.hosts.desk.shown();
        match (view, &mut self.loaded) {
            (None, None) => {}
            (Some(view), Some(loaded)) if view.opening == loaded.view.opening => {
                if view.revision != loaded.view.revision
                    || !Arc::ptr_eq(&view.project, &loaded.view.project)
                {
                    loaded.view = view;
                    self.renew_facts();
                }
            }
            (view, _) => {
                self.leave(view.as_ref());
                self.loaded = view.and_then(|view| self.load(view));
            }
        }
    }

    pub(super) fn renew_facts(&mut self) {
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        let desk = &*self.shared.hosts.desk;
        let facts = on_project(desk, loaded.view.opening, |session| EditFacts::of(session));
        if let Some(facts) = facts {
            loaded.facts = facts;
        }
    }

    /// Stops what the agents of a project do that isn't open any more, and saves it.
    fn leave(&mut self, next: Option<&ProjectView>) {
        self.note_left();
        let Some(loaded) = &self.loaded else {
            return;
        };
        let folder = loaded.view.folder.clone();
        let agents: Vec<_> = loaded
            .members
            .iter()
            .map(|member| member.info.id.clone())
            .collect();
        let place = match next {
            Some(next) if next.folder == folder => Place::Opening(next.opening),
            _ => Place::Folder(folder),
        };
        let reason = if next.is_some() { REPLACED } else { CLOSED };
        for agent in agents {
            if let Some(session) = self.member(&agent).and_then(|member| member.session) {
                self.close(session, true);
            }
            let ended = Ended {
                error: Some(reason.to_string()),
                ..Ended::with(TurnStatus::Cancelled)
            };
            if self.settle_turn(&agent, ended) {
                self.save_to(&agent, &place);
            }
        }
        self.loaded = None;
    }

    fn load(&mut self, view: ProjectView) -> Option<Loaded> {
        let folder = view.folder.clone();
        let desk = &*self.shared.hosts.desk;
        let kept = on_project(desk, view.opening, move |session| {
            let history = session.storage_mut().history_mut();
            let agents = roster::read(history.agent_list());
            let agents = agents
                .into_iter()
                .filter(|agent| agent.archived_at.is_none());
            let read = |agent: SavedAgent| {
                let chat = SavedChat::load(history, &folder, &agent.id);
                (agent, chat.map_err(|error| error.to_string()))
            };
            Kept {
                agents: agents.map(read).collect(),
                facts: EditFacts::of(session),
                revision: session.revision(),
            }
        })?;
        let revision = kept.revision;
        let members = kept
            .agents
            .into_iter()
            .map(|(info, chat)| member(info, chat, revision));
        let mut loaded = Loaded {
            plan: Arc::new(plan::load(&view.folder)),
            members: members.collect(),
            names: None,
            facts: kept.facts,
            view,
        };
        self.recall_left(&mut loaded);
        Some(loaded)
    }

    pub(super) fn folder(&self) -> Option<PathBuf> {
        self.loaded
            .as_ref()
            .map(|loaded| loaded.view.folder.clone())
    }
}

/// For an agent that has worked here before, the opening itself is news: the project may have
/// changed while it was closed.
fn member(info: SavedAgent, chat: Result<SavedChat, String>, revision: i64) -> Member {
    let mut member = Member::new(info, revision);
    let chat = match chat {
        Ok(chat) => chat,
        Err(error) => {
            tracing::error!("the chat of an agent can't be read: {error}");
            member.unreadable = Some(error);
            return member;
        }
    };
    if !chat.turns.is_empty() {
        member.seen_to = revision - 1;
    }
    let held = |turn: uncut_protocol::agent::Turn| Held {
        is_saved: !chat.cut_off.contains(&turn.id),
        turn: Arc::new(turn),
        bounds: Bounds::default(),
    };
    member.turns = chat.turns.into_iter().map(held).collect();
    member.carried = chat.note;
    member.conversation = chat.conversation;
    member.context = chat.context;
    member.thread_start = chat.thread_start;
    member.waits_for_user = chat.queued.is_some();
    member.queued = chat.queued;
    member.warning = chat.is_conversation_lost.then(|| NEW_CHAT.to_string());
    member
}
