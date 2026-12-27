//! An agent's chat as it is kept with the project: its turns, and what its next one needs.

mod old_file;
mod read;

use std::path::Path;

use serde::de::DeserializeOwned;
use uncut_compat::json;
use uncut_protocol::agent::{
    AgentAccess, ContextUse, DEFAULT_AGENT, QueuedMessage, Turn, TurnStatus,
};
use uncut_store::history::{AgentField, AgentRecord, History, HistoryError, TurnRecord};
use uncut_store::iso_now;

use crate::session::Conversation;
use old_file::OldFile;
pub use read::turn as read_turn;

const WAITS_FOR_YOU: &str = "It was saved with this project and waits until you send it.";

/// The most of an own tool's answer that is kept with its step.
pub const LONGEST_RESULT: usize = 4000;

#[derive(Clone, Debug, Default)]
pub struct SavedChat {
    /// The id the agent's program gave its conversation.
    pub conversation: Option<Conversation>,
    /// The project had something else in place of such an id.
    pub is_conversation_lost: bool,
    pub turns: Vec<Turn>,
    /// Changes by others that the next message has to tell.
    pub note: String,
    /// When the current chat started. Earlier turns are of earlier chats.
    pub thread_start: Option<String>,
    pub context: Option<ContextUse>,
    pub queued: Option<QueuedMessage>,
    /// Turns that were cut off when Uncut ended. They are to be saved as they are here.
    pub cut_off: Vec<String>,
}

/// Why a chat can't be read. Nothing may be saved over it.
#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error(transparent)]
    History(#[from] HistoryError),
    #[error("{0}")]
    OldFile(std::io::Error),
}

impl SavedChat {
    pub fn load(history: &mut History, folder: &Path, agent_id: &str) -> Result<Self, ChatError> {
        let old = match agent_id == DEFAULT_AGENT {
            true => OldFile::find(folder).map_err(ChatError::OldFile)?,
            false => None,
        };
        let chat = Self::of(history.agent(agent_id)?, folder);
        Ok(match old {
            Some(old) => old.move_into(history, chat)?,
            None => chat,
        })
    }

    /// The chat of a copied project starts anew: the original goes on with its conversation.
    fn of(mut record: AgentRecord, folder: &Path) -> Self {
        let is_running = |turn: &&serde_json::Value| turn["status"] == "running";
        let cut_off = record.turns.iter().filter(is_running);
        let cut_off = cut_off.filter_map(|turn| turn["id"].as_str());
        let mut chat = Self {
            cut_off: cut_off.map(str::to_string).collect(),
            turns: record.turns.iter().filter_map(read_turn).collect(),
            note: record
                .fields
                .remove(&AgentField::PendingNote)
                .unwrap_or_default(),
            queued: queued_of(record.fields.remove(&AgentField::Queued)),
            ..Self::default()
        };
        let conversation = record.fields.remove(&AgentField::SessionId);
        let saved_from = record.fields.remove(&AgentField::SessionFolder);
        let is_copy = conversation.is_some()
            && saved_from.is_some_and(|saved| is_another_project(Path::new(&saved), folder));
        if is_copy {
            chat.thread_start = Some(iso_now());
            return chat;
        }
        chat.thread_start = record.fields.remove(&AgentField::ThreadStart);
        chat.context = from_json(record.fields.remove(&AgentField::Context));
        chat.go_on_with(conversation);
        chat
    }

    /// What is no id begins a new chat.
    fn go_on_with(&mut self, saved: Option<String>) {
        self.conversation = saved.as_deref().and_then(Conversation::parse);
        self.is_conversation_lost = saved.is_some() && self.conversation.is_none();
        if self.is_conversation_lost {
            self.thread_start = Some(iso_now());
            self.context = None;
        }
    }
}

/// A message that waited when the project was closed. Whoever made the project could have written it,
/// so it waits for the user and doesn't bring the widest access along.
fn queued_of(saved: Option<String>) -> Option<QueuedMessage> {
    let mut queued: QueuedMessage = from_json(saved)?;
    queued.problem = Some(WAITS_FOR_YOU.to_string());
    let access = &mut queued.message.access;
    *access = access.filter(|access| *access != AgentAccess::Auto);
    Some(queued)
}

fn from_json<T: DeserializeOwned>(text: Option<String>) -> Option<T> {
    serde_json::from_str(&text?).ok()
}

/// The folder a conversation belongs to, the same however the project was opened.
pub fn home_of(folder: &Path) -> String {
    let real = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    real.display().to_string()
}

fn is_another_project(saved: &Path, folder: &Path) -> bool {
    home_of(saved) != home_of(folder) && saved.join("project.json").exists()
}

/// Revisions the project was at when a turn started and ended.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bounds {
    pub start: Option<i64>,
    pub end: Option<i64>,
}

pub fn record(turn: &Turn, bounds: Bounds) -> TurnRecord {
    TurnRecord {
        id: turn.id.clone(),
        prompt: turn.prompt.clone(),
        status: turn.status.as_str().to_string(),
        started_at: turn.started_at.clone(),
        finished_at: turn.finished_at.clone(),
        start_revision: bounds.start,
        end_revision: bounds.end,
        data: json::canonical(serde_json::to_value(turn).unwrap_or_default()),
    }
}

/// A turn that was running when Uncut ended isn't any more.
fn end_cut_off(turn: &mut Turn) {
    if turn.status == TurnStatus::Running {
        turn.status = TurnStatus::Error;
        let error = "Interrupted: Uncut stopped while the agent was working.";
        turn.error = Some(error.to_string());
    }
}
