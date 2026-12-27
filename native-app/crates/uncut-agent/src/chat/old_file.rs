//! `agent/turns.json`, where chats were kept before `history.db`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use serde_json::Value;
use uncut_compat::json;
use uncut_protocol::agent::DEFAULT_AGENT;
use uncut_store::history::{AgentChange, AgentField, History, HistoryError};
use uncut_store::place_in_project;

use super::{Bounds, SavedChat, read_turn, record};
use crate::session::Conversation;

const PLACE: &str = "agent/turns.json";

pub(super) struct OldFile {
    project: PathBuf,
    content: Value,
}

impl OldFile {
    /// A file without turns in it is put aside, so that it never is written over.
    pub fn find(folder: &Path) -> io::Result<Option<Self>> {
        let project = folder.to_path_buf();
        let text = match fs::read_to_string(project.join(PLACE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) if error.kind() != io::ErrorKind::InvalidData => return Err(error),
            read => read.unwrap_or_default(),
        };
        match json::parse(&text) {
            Ok(content) if content["turns"].is_array() => Ok(Some(Self { project, content })),
            _ => {
                rename(&project, "unreadable");
                Ok(None)
            }
        }
    }

    /// Adds what the history hasn't. The file is renamed once the history keeps all of it.
    pub fn move_into(
        self,
        history: &mut History,
        chat: SavedChat,
    ) -> Result<SavedChat, HistoryError> {
        let text = |key: &str| {
            self.content[key]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        };
        let old = self.content["turns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(read_turn);
        let is_new = |id: &str| !chat.turns.iter().any(|turn| turn.id == id);
        let old: Vec<_> = old.filter(|turn| is_new(&turn.id)).collect();
        let mut chat = SavedChat {
            note: match chat.note.is_empty() {
                true => text("pendingNote").unwrap_or_default(),
                false => chat.note.clone(),
            },
            ..chat
        };
        if chat.conversation.is_none() && !chat.is_conversation_lost {
            chat.go_on_with(text("sessionId"));
        }
        chat.turns.extend(old);
        chat.turns.sort_by(|a, b| a.started_at.cmp(&b.started_at));
        history.save_agent(&AgentChange {
            fields: vec![
                (AgentField::SessionId, as_saved(chat.conversation.as_ref())),
                (AgentField::PendingNote, Some(chat.note.clone())),
            ],
            turns: chat
                .turns
                .iter()
                .map(|turn| record(turn, Bounds::default()))
                .collect(),
            ..AgentChange::new(DEFAULT_AGENT)
        })?;
        if history.is_saved() {
            rename(&self.project, "migrated");
        }
        chat.cut_off.clear();
        Ok(chat)
    }
}

fn as_saved(conversation: Option<&Conversation>) -> Option<String> {
    conversation.map(|it| it.as_saved().to_string())
}

fn rename(project: &Path, what: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let name = format!("turns.{what}-{}.json", now.as_millis());
    let renamed = place_in_project(project, PLACE)
        .and_then(|place| fs::rename(&place, place.with_file_name(name)));
    if let Err(error) = renamed {
        tracing::error!("couldn't rename {PLACE}: {error}");
    }
}
