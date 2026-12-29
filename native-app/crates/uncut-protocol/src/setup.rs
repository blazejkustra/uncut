//! What Uncut needs on this computer, and whether the first start is behind the user.

use serde::{Deserialize, Serialize};

/// Which programs to look at: `claude`, `codex`, `argent`, `ffmpeg` and `whisper`. All of them when
/// it says nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupAsked {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SetupStatus {
    Ready,
    NeedsLogin,
    Missing,
    /// It is here, and doesn't say whether it is signed in.
    Warning,
    Error,
}

/// How to get further, with a command for a terminal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupFix {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupCheck {
    pub id: String,
    pub name: String,
    pub status: SetupStatus,
    pub optional: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<SetupFix>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupDone {
    pub onboarded: bool,
}
