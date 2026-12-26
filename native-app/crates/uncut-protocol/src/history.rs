//! The history of the open project.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uncut_model::Project;

use crate::methods::model_value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RevisionKind {
    Initial,
    Edit,
    UndoTurn,
    External,
    Jump,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RevisionAuthor {
    User,
    Agent,
    External,
    Import,
}

/// A revision of the project. The steps of undo and redo aren't listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub revision: u64,
    pub at: String,
    pub kind: RevisionKind,
    pub author: RevisionAuthor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub label: String,
    pub lines: Vec<String>,
    /// Whether its change is in the project as it is now.
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryState {
    pub dir: String,
    pub revision: u64,
    /// Saved with the project. When it isn't, `problem` says why.
    pub persistent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    pub total: usize,
    /// The newest first, and only the newest of a long history.
    pub entries: Vec<HistoryEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionAt {
    pub revision: u64,
}

/// The project as it was at a revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PastProject {
    pub revision: u64,
    #[serde(with = "model_value")]
    pub project: Arc<Project>,
}
