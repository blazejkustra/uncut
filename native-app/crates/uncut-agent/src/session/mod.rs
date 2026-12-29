//! A program of an agent, Claude Code or Codex, that stays between turns.

mod arguments;
mod bridge;
pub mod codex;
pub mod codex_items;
mod conversation;
pub mod folder;
mod program;
pub mod words;
pub mod writing;

use std::path::PathBuf;

use serde_json::Value;
use tempfile::TempDir;
use uncut_protocol::agent::AgentProvider;

pub use arguments::{Arguments, Rules};
pub use bridge::{BridgeProgram, SOCKET_VARIABLE, TOKEN_VARIABLE};
pub use conversation::Conversation;
pub use program::{Ending, Heard, Listener, Program};

use crate::claude_skills::ClaudeSkill;
use crate::permissions::Access;
use codex::Link;

pub type SessionId = u64;

/// What a session is started with. A message that needs another one starts another session, which
/// goes on with the conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub provider: AgentProvider,
    pub program: PathBuf,
    pub model: Option<String>,
    pub effort: Option<&'static str>,
    pub access: Access,
    /// Folders the user gave to the chat, sorted.
    pub folders: Vec<String>,
    pub claude_skills: Vec<ClaudeSkill>,
    pub system_prompt: String,
}

#[derive(Debug)]
pub struct Session {
    pub agent: String,
    pub setup: Setup,
    /// Uncut's tools know the session by it.
    pub token: String,
    /// Gone with the session.
    pub _folder: TempDir,
    pub program: Program,
    /// The turn it works on.
    pub turn: Option<String>,
    /// It takes no more messages.
    pub is_closed: bool,
    /// The conversation it was told to go on with.
    pub resumes: Option<String>,
    pub thinking: Option<String>,
    pub has_fresh_prompt: bool,
    /// Its program has said that it started.
    pub has_started: bool,
    /// A turn of it is over.
    pub has_worked: bool,
    /// Its first question to be answered.
    pub handshake: Option<String>,
    pub is_ready: bool,
    /// The message that waits until it is ready.
    pub waiting: Option<Value>,
    pub model: Option<String>,
    /// Where its sign-in came from, as Claude Code calls it. Never a key.
    pub sign_in: Option<String>,
    pub tools_length: usize,
    pub window: Option<f64>,
    pub compact_at: Option<f64>,
    /// The question about its context that has no answer yet, and whether it follows a compaction.
    pub context_question: Option<(String, bool)>,
    pub codex: Link,
}

impl Session {
    pub fn new(
        agent: String,
        setup: Setup,
        token: String,
        folder: TempDir,
        program: Program,
    ) -> Self {
        Self {
            agent,
            setup,
            token,
            _folder: folder,
            program,
            turn: None,
            is_closed: false,
            resumes: None,
            thinking: None,
            has_fresh_prompt: false,
            has_started: false,
            has_worked: false,
            handshake: None,
            is_ready: false,
            waiting: None,
            model: None,
            sign_in: None,
            tools_length: 0,
            window: None,
            compact_at: None,
            context_question: None,
            codex: Link::default(),
        }
    }

    pub fn is_codex(&self) -> bool {
        self.setup.provider == AgentProvider::Codex
    }

    /// The folders of its skills, which it reads without asking.
    pub fn skill_folders(&self) -> impl Iterator<Item = String> {
        self.setup
            .claude_skills
            .iter()
            .map(|skill| skill.folder.display().to_string())
    }
}

/// A new secret for a session.
pub fn new_token() -> String {
    let parts = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()];
    parts.map(|part| part.simple().to_string()).concat()
}
