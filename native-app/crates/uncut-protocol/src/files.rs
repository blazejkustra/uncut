//! The folders of the computer that the service runs on, for a window on another one.

use serde::{Deserialize, Serialize};

/// Without a folder it is the home folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderAsked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EntryKind {
    #[serde(rename = "dir")]
    Folder,
    #[serde(rename = "file")]
    File,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    pub kind: EntryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// A folder with a project in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<bool>,
}

/// Folders come first. Hidden entries are left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderListing {
    pub dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub home: String,
    pub entries: Vec<FolderEntry>,
}
