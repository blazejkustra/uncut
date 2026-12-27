//! The search in what is said and seen in the media of every project.

use serde::{Deserialize, Serialize};

use crate::recent_media::MediaOfProject;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FootageKind {
    Video,
    Image,
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FootageSource {
    Speech,
    /// A description of the picture.
    Visual,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FootageSearch {
    pub query: String,
    pub this_project: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootageFound {
    pub hits: Vec<FootageHit>,
}

/// A moment of a clip, in seconds of its file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootageHit {
    pub id: String,
    pub fingerprint: String,
    pub source: FootageSource,
    pub start: f64,
    pub end: f64,
    /// The words around the match.
    pub before: String,
    #[serde(rename = "match")]
    pub matched: String,
    pub after: String,
    pub path: String,
    pub name: String,
    pub kind: FootageKind,
    pub project: MediaOfProject,
    /// Its media, when the open project has it. Without one it has to be imported first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// For `media.recentImport`.
    pub recent: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FootagePhase {
    Idle,
    Running,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FootageWait {
    Export,
    /// The speech model is being downloaded.
    Model,
}

/// The index for the open project, and what it does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootageStatus {
    pub phase: FootagePhase,
    /// Those that have a sound.
    pub clips: u32,
    pub indexed: u32,
    pub failed: u32,
    /// Indexed in all projects.
    pub everywhere: u32,
    pub progress: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<FootageWait>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Another number whenever a search may find something else.
    pub revision: u64,
}
