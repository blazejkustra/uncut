//! How an agent's program starts the bridge to Uncut's tools.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub const SOCKET_VARIABLE: &str = "UNCUT_AGENT_SOCKET";
pub const TOKEN_VARIABLE: &str = "UNCUT_AGENT_TOKEN";

/// The longest a call may take, in seconds: a card or a long render can hold it.
const LONGEST_CALL: u32 = 3600;

/// The program with `mcp-bridge` in it.
#[derive(Clone, Debug)]
pub struct BridgeProgram {
    pub program: PathBuf,
    pub arguments: Vec<String>,
}

impl BridgeProgram {
    fn server(&self, socket: &Path, token: &str) -> Value {
        json!({
            "command": self.program,
            "args": self.arguments,
            "env": { SOCKET_VARIABLE: socket, TOKEN_VARIABLE: token },
        })
    }

    /// The file for `--mcp-config`. Every tool is there from the start, never behind a search.
    pub fn for_claude(&self, socket: &Path, token: &str) -> Value {
        let mut server = self.server(socket, token);
        server["alwaysLoad"] = true.into();
        json!({ "mcpServers": { "uncut": server } })
    }

    /// Uncut decides about its own tools itself, so Codex asks nobody.
    pub fn for_codex(&self, socket: &Path, token: &str) -> Value {
        let mut server = self.server(socket, token);
        server["default_tools_approval_mode"] = "approve".into();
        server["tool_timeout_sec"] = LONGEST_CALL.into();
        json!({ "mcp_servers": { "uncut": server } })
    }
}
