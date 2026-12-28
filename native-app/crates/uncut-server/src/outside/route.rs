//! Which project a message is for, when it comes from an `uncut mcp` that the app keeps one from.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const FOLDER: &str = "uncut/project";
const NOT_OPEN_HERE: i32 = -32001;
const PORT: u16 = 47821;

/// Where the app listens. Tests take another one.
pub fn port() -> u16 {
    let asked = std::env::var("UNCUT_MCP_PORT").ok();
    asked.and_then(|port| port.parse().ok()).unwrap_or(PORT)
}

/// The only project that may answer the message. None: the one that the user works on.
pub fn folder_asked_for(message: &Value) -> Option<PathBuf> {
    let folder = message["params"]["_meta"][FOLDER].as_str()?;
    Some(folder.into())
}

pub(super) fn ask_for(message: &mut Value, folder: &Path) {
    message["params"]["_meta"][FOLDER] = folder.display().to_string().into();
}

/// The answer to a ping, with the project that is open here.
pub(super) fn pong(open: Option<PathBuf>) -> Value {
    match open {
        Some(folder) => json!({ "_meta": { FOLDER: folder.display().to_string() } }),
        None => json!({}),
    }
}

pub(super) fn folder_in(pong: &Value) -> Option<PathBuf> {
    let folder = pong["result"]["_meta"][FOLDER].as_str()?;
    Some(folder.into())
}

/// No window has the project that was asked for.
pub fn not_open_here(message: &Value) -> Value {
    let error = json!({ "code": NOT_OPEN_HERE, "message": "This project isn't open here." });
    json!({ "jsonrpc": "2.0", "id": message["id"], "error": error })
}

pub(super) fn is_not_open_here(answer: &Value) -> bool {
    answer["error"]["code"] == NOT_OPEN_HERE
}
