//! Which project a message is for, when it comes from an `uncut mcp` that the app keeps one from.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use uncut_protocol::ExportPhase;

use crate::service::Core;

const FOLDER: &str = "uncut/project";
const PROGRESS: &str = "uncut/export";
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
    let folder = folder.display().to_string();
    meta_of(&mut message["params"]).insert(FOLDER.into(), folder.into());
}

/// `_meta` of the params of a message or of a result.
pub(super) fn meta_of(value: &mut Value) -> &mut Map<String, Value> {
    if !value.is_object() {
        *value = json!({});
    }
    let meta = &mut value["_meta"];
    if !meta.is_object() {
        *meta = json!({});
    }
    meta.as_object_mut().expect("it was just made one")
}

/// A ping that asks for the progress of the export too.
pub(super) fn ask_how_far() -> Value {
    json!({ "jsonrpc": "2.0", "id": 0, "method": "ping", "params": { "_meta": { PROGRESS: true } } })
}

pub(super) fn asks_how_far(message: &Value) -> bool {
    message["method"] == "ping" && message["params"]["_meta"][PROGRESS] == true
}

/// In percent.
pub(super) fn how_far(pong: &Value) -> Option<u64> {
    pong["result"]["_meta"][PROGRESS].as_u64()
}

/// The answer to a ping, with the project that is open here and the progress of an agent's export.
pub(super) fn pong(core: &Core) -> Value {
    let mut pong = json!({});
    let Some(folder) = core.shown.folder() else {
        return pong;
    };
    let meta = meta_of(&mut pong);
    meta.insert(FOLDER.into(), folder.display().to_string().into());
    let mut exports = core.exports.jobs().now().into_iter();
    let export = exports.rfind(|job| job.agent == Some(true));
    if let Some(export) = export.filter(|job| job.phase == ExportPhase::Rendering) {
        let progress = (export.progress * 100.0).round() as u64;
        meta.insert(PROGRESS.into(), progress.into());
    }
    pong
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
