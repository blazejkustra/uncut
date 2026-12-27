//! The agents that work on the open project: Claude Code and Codex.

mod models;
mod plan;
mod state;
mod turn;

use serde::{Deserialize, Serialize};

pub use models::*;
pub use plan::*;
pub use state::*;
pub use turn::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentProvider {
    #[default]
    Claude,
    Codex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentEffort {
    Low,
    Medium,
    High,
    Max,
}

impl AgentEffort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }
}

/// What the agent may do in a turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentAccess {
    Look,
    Ask,
    #[default]
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/gif")]
    Gif,
    #[serde(rename = "image/webp")]
    Webp,
}

impl ImageType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentImage {
    pub name: String,
    pub mime_type: ImageType,
    /// In base64.
    pub data: String,
}

/// In project frames.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

/// What an export could be limited to when the message was sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExportSpans {
    /// Between the In and Out marks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Span>,
}

/// A message to an agent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub prompt: String,
    /// Where the playhead is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<i64>,
    /// The id of the selected item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Vec<Mention>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<AgentProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<AgentEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<AgentAccess>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<AgentImage>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranges: Option<ExportSpans>,
    /// None: the first agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SendMessage {
    #[serde(flatten)]
    pub message: Message,
    /// While the agent works the message waits and takes the place of the one that waited. An
    /// empty prompt takes that one back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue: bool,
}

/// None when the message waits for the running turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
}

/// None: the first agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhichAgent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAt {
    pub agent_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnAt {
    pub turn_id: String,
}

/// One edit of a turn, by the revision it led to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditAt {
    pub turn_id: String,
    pub revision: i64,
}

/// The user's answer to a card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardReply {
    pub id: String,
    pub allow: bool,
    /// The screen or window to record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<QuestionAnswer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<Vec<StoryboardBeat>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Always for this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always: Option<bool>,
}

/// Not accepted: the card was answered, too old or gone with its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardAccepted {
    pub accepted: bool,
}

/// A recording the agent asked for, or why there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenTake {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restored {
    pub restored: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStarted {
    pub thread_start: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAgent {
    /// None: named after its focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub focus: AgentFocus,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_state_has_the_wire_shape_of_today() {
        let wire = json!({
            "dir": "/Movies/A.uncut",
            "agents": [{
                "id": "ag-main", "name": "Editor", "focus": "general", "colour": "#3b82f6",
                "status": "waiting", "running": "turn-1",
                "approval": {
                    "id": "c1", "turnId": "turn-1", "text": "Run a command", "estimate": 0.5,
                    "permission": { "tool": "Bash", "target": "ls", "always": true },
                },
            }],
            "provider": "Claude Code",
            "running": "turn-1",
            "turns": [{
                "id": "turn-1", "prompt": "Trim it", "startedAt": "2026-01-01T00:00:00.000Z",
                "status": "running",
                "items": [{ "kind": "step", "text": "Read the timeline", "tool": "project_read", "status": "running" }],
                "edits": [{ "revision": 4, "summary": "Trim", "lines": ["Trimmed a"], "at": 0 }],
                "undo": { "state": "none" },
            }],
        });
        let state: AgentState = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(state.turns[0].turn.id, "turn-1");
        assert_eq!(serde_json::to_value(&state).unwrap(), wire);
    }

    #[test]
    fn a_message_that_waits_says_so_beside_its_fields() {
        let sent: SendMessage =
            serde_json::from_value(json!({ "prompt": "Louder", "queue": true, "access": "ask" }))
                .unwrap();
        assert!(sent.queue);
        assert_eq!(sent.message.access, Some(AgentAccess::Ask));
        let plain = SendMessage {
            message: sent.message,
            queue: false,
        };
        let wire = serde_json::to_value(&plain).unwrap();
        assert_eq!(wire, json!({ "prompt": "Louder", "access": "ask" }));
    }
}
