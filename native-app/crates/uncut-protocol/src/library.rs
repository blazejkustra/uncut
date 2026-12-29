//! The sound library: free sounds from online sources, those that come with Uncut, and the user's
//! own folders.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    Music,
    Sfx,
}

/// Where online sounds come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibrarySource {
    Openverse,
    /// With the user's own key.
    Freesound,
}

/// The only licences that are offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryLicence {
    Cc0,
    /// The maker has to be named.
    By,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryLength {
    Short,
    Medium,
    Long,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibrarySearch {
    pub kind: LibraryKind,
    pub query: String,
    /// Openverse without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<LibrarySource>,
    #[serde(default, rename = "license", skip_serializing_if = "Option::is_none")]
    pub licence: Option<LibraryLicence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<LibraryLength>,
    /// Only whole songs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub songs: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryHit {
    pub source: LibrarySource,
    pub id: String,
    pub title: String,
    pub creator: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator_url: Option<String>,
    /// The page of the sound.
    pub landing_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(rename = "license")]
    pub licence: LibraryLicence,
    #[serde(rename = "licenseVersion")]
    pub licence_version: String,
    #[serde(rename = "licenseUrl")]
    pub licence_url: String,
    /// The line that names its maker.
    pub attribution: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filetype: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitScope {
    Minute,
    Day,
}

/// A source takes no more searches for now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryLimit {
    pub scope: LimitScope,
    /// When it does again.
    pub until: String,
}

/// The searches that a source still takes, as it says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchesLeft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minute: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibraryResult {
    pub hits: Vec<LibraryHit>,
    pub total: f64,
    pub page: f64,
    pub pages: f64,
    pub source: LibrarySource,
    /// No request went out for it.
    pub cached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<LibraryLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<SearchesLeft>,
    /// What was searched for, when it isn't what was typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searched: Option<String>,
    /// The name of the famous sound that was meant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// Why the results only sound like it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryState {
    /// Those that can be searched now.
    pub sources: Vec<LibrarySource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<LibraryLimit>,
}

/// `openverse:<id>`, `freesound:<id>`, `sfx:<id>` or `folder:<id>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichSound {
    pub id: String,
}

/// A sound that is in the project's folder now. The project itself isn't changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddedSound {
    /// From the project's folder.
    pub path: String,
    pub seconds: f64,
    pub name: String,
    /// The `source` of its media, with its credits.
    pub source: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundFoldersAsked {
    /// Looks at the disk again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rescan: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderAt {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichFolder {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSound {
    pub id: String,
    /// The id of its folder.
    pub folder: String,
    pub name: String,
    /// Its path from the folder.
    pub rel: String,
    pub ext: String,
    pub bytes: u64,
}

/// A folder that Uncut lists without the user having added it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemFolder {
    /// The songs of the Music app that can be used.
    Music,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundFolder {
    pub id: String,
    pub path: String,
    pub name: String,
    pub sounds: Vec<FolderSound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
    /// It has more than are listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemFolder>,
    /// Songs that can't be used, such as those of Apple Music.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<u32>,
}
