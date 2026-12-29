use serde::{Deserialize, Serialize};
use uncut_protocol::agent::AgentAccess;

/// What the agent may do in a chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Reads and looks, never changes the project.
    Look,
    /// Big changes, commands and files wait for a yes.
    Ask,
    #[default]
    Auto,
}

impl Access {
    pub fn name(self) -> &'static str {
        match self {
            Self::Look => "Look only",
            Self::Ask => "Ask first",
            Self::Auto => "Auto",
        }
    }

    /// Claude Code's own `--permission-mode`.
    pub fn mode(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Look | Self::Ask => "default",
        }
    }
}

impl From<AgentAccess> for Access {
    fn from(access: AgentAccess) -> Self {
        match access {
            AgentAccess::Look => Self::Look,
            AgentAccess::Ask => Self::Ask,
            AgentAccess::Auto => Self::Auto,
        }
    }
}
