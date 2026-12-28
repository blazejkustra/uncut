//! A message to an agent and everything that came of it.

use serde::{Deserialize, Serialize};

use super::plan::{Brief, Review, Storyboard};

/// Times are ISO 8601 texts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: String,
    pub prompt: String,
    /// What the `@label`s of the prompt point at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Vec<MentionLabel>>,
    /// What the agent was told of changes made by others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Names of files in `.cache/agent-images/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<String>>,
    /// None: the agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Folders the prompt named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<Vec<ListedFolder>>,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    pub status: TurnStatus,
    pub items: Vec<TurnItem>,
    pub edits: Vec<TurnEdit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<String>,
    /// Estimated, in dollars, on the user's own keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<f64>,
    /// Graphics the turn wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphics: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<Cleanup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TurnKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacted: Option<Compacted>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redone_at: Option<String>,
    /// None: the first agent, from before there were several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// When its chat began. None: the agent's first chat, and turns from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_start: Option<String>,
    /// Copies of the project that the turn made or worked on. Their edits are in their own history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<TurnCopy>,
}

impl Turn {
    /// One that runs and has nothing in it yet.
    pub fn begun(id: String, prompt: String, started_at: String) -> Self {
        Self {
            id,
            prompt,
            started_at,
            status: TurnStatus::Running,
            items: Vec::new(),
            edits: Vec::new(),
            mentions: None,
            note: None,
            images: None,
            model: None,
            folders: None,
            finished_at: None,
            error: None,
            seconds: None,
            undone_at: None,
            spend: None,
            graphics: None,
            cleanup: None,
            kind: None,
            compacted: None,
            copies: Vec::new(),
            redone_at: None,
            agent_id: None,
            thread_start: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnStatus {
    Running,
    Done,
    Error,
    Cancelled,
}

impl TurnStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnKind {
    /// The user's `/compact`.
    Compact,
}

/// The agent's program made its conversation shorter during the turn. Counts are tokens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Compacted {
    /// "manual" or "auto".
    pub trigger: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<f64>,
}

/// What the end of the turn took away because nothing used it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cleanup {
    /// Now in `.cache/trash/<turn>/`.
    pub graphics: Vec<String>,
    pub tracks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListedFolder {
    pub path: String,
    pub files: usize,
    pub folders: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnItem {
    pub kind: ItemKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<StepStatus>,
    /// Still being written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What it is doing, in the present tense, while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
    /// What a tool of the agent's own answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<Box<ItemCard>>,
}

impl TurnItem {
    pub fn text(kind: ItemKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            tool: None,
            status: None,
            live: None,
            error: None,
            doing: None,
            result: None,
            card: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.status == Some(StepStatus::Running)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Text,
    Step,
    Thinking,
    Card,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Running,
    Done,
    Error,
}

/// A question with its answer, the brief, the storyboard or a review, as the turn showed it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemCard {
    #[serde(rename = "type")]
    pub kind: CardKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Question>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<QuestionAnswer>,
    /// "answered", "skipped", "approved", "declined" or "auto".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<Brief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storyboard: Option<Storyboard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critic: Option<CriticRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl ItemCard {
    pub fn new(kind: CardKind) -> Self {
        Self {
            kind,
            question: None,
            answer: None,
            outcome: None,
            brief: None,
            storyboard: None,
            review: None,
            critic: None,
            text: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardKind {
    Question,
    Brief,
    Storyboard,
    Review,
    Brand,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub question: String,
    pub options: Vec<Choice>,
    pub multi: bool,
    pub free_text: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestionAnswer {
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A round of the critic, while it runs and after.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriticRun {
    pub round: f64,
    pub status: CriticStatus,
    pub line: String,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CriticStatus {
    Running,
    Passed,
    Failed,
    Unresolved,
    Error,
}

/// Another project that a turn worked on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnCopy {
    pub dir: String,
    pub name: String,
    /// This turn made it.
    pub is_new: bool,
    pub edits: Vec<TurnEdit>,
}

/// An edit the agent made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnEdit {
    pub revision: i64,
    pub summary: String,
    /// Every op in words.
    pub lines: Vec<String>,
    /// The place in the turn's items of the step that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<usize>,
    /// The media it added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MentionKind {
    Media,
    Item,
    Track,
    Marker,
    Moment,
    Range,
    Effect,
    Transition,
    Region,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MentionLabel {
    pub kind: MentionKind,
    pub label: String,
}

/// Something the user pointed at. The prompt has `@label`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mention {
    pub kind: MentionKind,
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<i64>,
    /// A part of the picture, in canvas pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<Area>,
}

/// In project frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}
