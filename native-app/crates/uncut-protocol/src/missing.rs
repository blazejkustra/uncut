//! Media whose files aren't where the project says, and where they are now.

use serde::{Deserialize, Serialize};
use uncut_model::Id;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingMedia {
    pub id: Id,
    pub name: String,
    /// The whole path of the file that isn't there.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Relink {
    /// Which media the file is. Without it `path` is a folder to look through for all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_id: Option<Id>,
    pub path: String,
}

/// A file that was found and can't stand in for the missing one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrongFile {
    pub name: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relinked {
    /// The media that have their files again.
    pub media: Vec<Id>,
    pub wrong: Vec<WrongFile>,
    /// What is still missing.
    pub missing: Vec<MissingMedia>,
}
