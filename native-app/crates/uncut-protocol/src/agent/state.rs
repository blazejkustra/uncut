//! The agents of the open project as a chat shows them.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::Message;
use super::plan::{AgentPlan, Storyboard};
use super::turn::{Question, Turn};

/// The agent every project has.
pub const DEFAULT_AGENT: &str = "ag-main";

/// The fields after `provider` are the first agent's, for clients from before several agents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentState {
    pub dir: String,
    /// Oldest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<AgentInfo>>,
    pub provider: String,
    pub running: Option<String>,
    /// Of every agent, oldest first.
    pub turns: Vec<AgentTurn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<AgentUi>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Approval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_take: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Arc<AgentPlan>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_start: Option<String>,
}

/// A state with only the turns that changed since the last one of the same stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateChange {
    #[serde(flatten)]
    pub state: AgentState,
    /// Every turn in order.
    pub turn_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentTurn {
    #[serde(flatten)]
    pub turn: Arc<Turn>,
    pub undo: TurnUndo,
}

/// Whether the turn can be undone or redone now, and why not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnUndo {
    pub state: UndoState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo: Option<RedoState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo_reason: Option<String>,
    /// The revisions of its edits that were taken back alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undone_edits: Vec<i64>,
    /// Its edits that can't be taken back alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needed_edits: Vec<NeededEdit>,
}

/// An edit that others build on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeededEdit {
    pub revision: i64,
    pub reason: String,
}

impl TurnUndo {
    pub fn new(state: UndoState) -> Self {
        Self {
            state,
            reason: None,
            redo: None,
            redo_reason: None,
            undone_edits: Vec::new(),
            needed_edits: Vec::new(),
        }
    }

    pub fn because(state: UndoState, reason: impl Into<String>) -> Self {
        Self {
            reason: Some(reason.into()),
            ..Self::new(state)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UndoState {
    None,
    Available,
    /// A later edit builds on it.
    Blocked,
    Unavailable,
    Undone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RedoState {
    Available,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub focus: AgentFocus,
    pub colour: String,
    pub status: AgentStatus,
    /// The id of its running turn.
    pub running: Option<String>,
    /// The card that waits for an answer first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Approval>,
    /// The cards behind it. The TypeScript app had room for one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approvals: Vec<Approval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_take: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<AgentCursor>,
    /// Goes out when the turn ends. Kept with the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<QueuedMessage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueuedMessage {
    #[serde(flatten)]
    pub message: Message,
    /// Why it couldn't be sent when its time came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatus {
    Idle,
    Working,
    Waiting,
}

/// What an agent is for. It steers and never forbids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentFocus {
    #[default]
    General,
    Cuts,
    Graphics,
    Look,
    Sound,
    Captions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiPanel {
    Media,
    Text,
    Elements,
    Audio,
    Inspector,
    Agent,
    Checks,
}

/// What the agent wants to show. A window follows each id once, and only when the user agreed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentUi {
    pub id: String,
    pub revision: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<UiPanel>,
}

/// Something a turn waits for the user with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub turn_id: String,
    /// "Generate a 4 s Veo video, about $1.60 on your Google key" for example.
    pub text: String,
    /// In dollars.
    pub estimate: f64,
    /// After this it counts as no. None: it waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenAsk>,
    /// A big change, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditAsk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Question>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storyboard: Option<Storyboard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<BrandAsk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<PermissionAsk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot: Option<BootAsk>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenAsk {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub seconds: f64,
    pub with_mic: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditAsk {
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandAsk {
    pub kit: String,
    pub changes: Vec<BrandFieldChange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandFieldChange {
    pub field: String,
    pub before: Vec<String>,
    pub after: Vec<String>,
}

/// A command, a file or an address the agent asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionAsk {
    pub tool: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Whether "Always for this session" is offered.
    pub always: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootAsk {
    pub device: String,
    pub name: String,
    pub platform: String,
    /// "iOS simulator" or "Android emulator".
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
}

/// How full the conversation is, in tokens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUse {
    pub used: f64,
    /// None until the agent's program said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<f64>,
    /// Estimated, as the two after it.
    pub system_tools: f64,
    pub conversation: f64,
    pub message: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<f64>,
    /// Where the conversation is made shorter by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<String>,
    /// An API key pays for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billed_to_key: Option<bool>,
}

/// Where an agent works. Never saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCursor {
    pub turn_id: String,
    /// The latest, oldest first.
    pub stops: Vec<CursorStop>,
    /// Its helpers.
    pub children: Vec<CursorChild>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CursorStop {
    /// Counts up in a turn.
    pub seq: usize,
    /// The place of the call in the turn's items.
    pub step: usize,
    pub label: String,
    pub target: CursorTarget,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CursorChild {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<CursorTarget>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorPlace {
    Item,
    Time,
    Words,
    Track,
    /// The agent panel's edge.
    #[default]
    Park,
    /// Where the cursor is already.
    Stay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemPart {
    Start,
    End,
    Centre,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CursorTarget {
    pub kind: CursorPlace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<ItemPart>,
    /// Frames into the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Numbers of words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
    /// Also over the picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<bool>,
}
