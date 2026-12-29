//! Media of every project on this computer, to use them again.

use serde::{Deserialize, Serialize};

use crate::footage::FootageKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaOrigin {
    Capture,
    Import,
    Generated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaOfProject {
    pub dir: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecentMediaSearch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// A kind or an origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecentMediaFound {
    pub entries: Vec<RecentMedia>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecentMedia {
    pub id: String,
    pub path: String,
    pub name: String,
    pub kind: FootageKind,
    pub origin: MediaOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    pub project: MediaOfProject,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    pub created: String,
    /// Whether it has a picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<bool>,
    /// Whether importing copies the file, which is in the folder of its project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichRecentMedia {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentMediaImported {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_id: Option<String>,
    pub name: String,
    pub copied: bool,
}
