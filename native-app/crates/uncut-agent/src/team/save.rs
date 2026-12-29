//! Chats go into the history of their project.

use std::path::PathBuf;
use std::sync::Arc;

use uncut_compat::json::stringify;
use uncut_protocol::agent::Turn;
use uncut_store::history::{AgentChange, AgentField, History};

use super::Team;
use super::member::{Held, Member};
use crate::chat::{home_of, record};
use crate::hosts::on_project;
use crate::notes::{Reader, note_since};

/// Where a chat is saved.
pub(super) enum Place {
    Opening(u64),
    /// The project isn't open any more.
    Folder(PathBuf),
}

impl Team {
    /// Saves what changed of the agent's chat.
    pub(super) fn save(&mut self, agent: &str) {
        if let Some(loaded) = &self.loaded {
            let place = Place::Opening(loaded.view.opening);
            self.save_to(agent, &place);
        }
    }

    pub(super) fn save_to(&mut self, agent: &str, place: &Place) {
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        let order = in_order(&loaded.members)
            .map(|held| held.turn.id.clone())
            .collect();
        let home = home_of(&loaded.view.folder);
        let member = loaded
            .members
            .iter_mut()
            .find(|member| member.info.id == agent);
        let Some(member) = member.filter(|member| member.unreadable.is_none()) else {
            return;
        };
        let change = change_of(member, order, home);
        let saved = match place {
            Place::Opening(opening) => {
                let desk = &*self.shared.hosts.desk;
                on_project(desk, *opening, move |session| {
                    session.storage_mut().history_mut().save_agent(&change)
                })
            }
            Place::Folder(folder) => Some(History::open(folder).save_agent(&change)),
        };
        match saved {
            Some(Ok(())) => {
                member
                    .turns
                    .iter_mut()
                    .for_each(|held| held.is_saved = true);
                member.is_queue_saved = true;
            }
            Some(Err(error)) => tracing::error!("an agent's chat can't be saved: {error}"),
            None => {}
        }
    }

    /// Keeps what the next messages have to tell saved while the user edits, so that closing the
    /// project doesn't lose it.
    pub(super) fn renew_notes(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let readers = loaded
            .members
            .iter()
            .map(|member| (self.reader(&member.info.id), member.seen_to));
        let readers: Vec<_> = readers.collect();
        let desk = &*self.shared.hosts.desk;
        let notes = on_project(desk, loaded.view.opening, move |session| {
            let notes = readers.into_iter().map(|(reader, since)| {
                let note = note_since(session, since, &reader);
                (reader.agent_id, note.text)
            });
            notes.collect::<Vec<_>>()
        });
        for (agent, note) in notes.into_iter().flatten() {
            if let Some(member) = self.member_mut(&agent)
                && member.pending != note
            {
                member.pending = note;
                self.save(&agent);
            }
        }
    }

    pub(super) fn reader(&self, agent: &str) -> Reader {
        let members = self.loaded.iter().flat_map(|loaded| &loaded.members);
        let names = members.map(|member| (member.info.id.clone(), member.info.name.clone()));
        Reader {
            agent_id: agent.to_string(),
            names: names.collect(),
        }
    }
}

/// The turns of every agent, oldest first.
pub(super) fn in_order(members: &[Member]) -> impl Iterator<Item = &Held> {
    let mut all: Vec<_> = members.iter().flat_map(|member| &member.turns).collect();
    all.sort_by(|a, b| started(&a.turn).cmp(started(&b.turn)));
    all.into_iter()
}

fn started(turn: &Arc<Turn>) -> &str {
    &turn.started_at
}

fn change_of(member: &Member, order: Vec<String>, home: String) -> AgentChange {
    let as_text = |value: Result<serde_json::Value, _>| value.ok().map(|value| stringify(&value));
    let context = member.context.as_ref();
    let mut fields = vec![
        (
            AgentField::SessionId,
            member
                .conversation
                .as_ref()
                .map(|it| it.as_saved().to_string()),
        ),
        (
            AgentField::PendingNote,
            Some(member.note_to_keep()).filter(|note| !note.is_empty()),
        ),
        (AgentField::ThreadStart, member.thread_start.clone()),
        (AgentField::SessionFolder, Some(home)),
        (
            AgentField::Context,
            context.and_then(|context| as_text(serde_json::to_value(context))),
        ),
    ];
    if !member.is_queue_saved {
        let queued = member.queued.as_ref();
        let queued = queued.and_then(|queued| as_text(serde_json::to_value(queued)));
        fields.push((AgentField::Queued, queued));
    }
    let changed = member.turns.iter().filter(|held| !held.is_saved);
    AgentChange {
        fields,
        turns: changed
            .map(|held| record(&held.turn, held.bounds))
            .collect(),
        order: Some(order),
        turn_ids: Some(
            member
                .turns
                .iter()
                .map(|held| held.turn.id.clone())
                .collect(),
        ),
        ..AgentChange::new(&member.info.id)
    }
}
