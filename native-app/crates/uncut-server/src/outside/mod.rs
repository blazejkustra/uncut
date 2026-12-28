//! Agents that aren't Uncut's, like Claude Code in a terminal or Cursor: they reach the open project
//! over MCP on this computer, once the user lets them in.

pub(crate) mod alone;
mod gateway;
mod kept;
mod project;
mod route;

use serde_json::{Map, Value, json};

use std::path::PathBuf;
use std::sync::Arc;

use crate::Service;
use crate::service::Core;

pub use gateway::{Answering, Forward, Gateway, ROUTE};
pub use kept::OutsideDoor;
pub use project::project_asked_for;
pub use route::{folder_asked_for, not_open_here, port};

const VERSION: &str = "2025-06-18";
const UNKNOWN_METHOD: i32 = -32601;
const REFUSED: i32 = -32000;
const INSTRUCTIONS: &str = include_str!("instructions.txt");

impl Service {
    /// The folder of the open project.
    pub fn open_folder(&self) -> Option<PathBuf> {
        self.core().shown.folder()
    }

    /// Whether another project may open here.
    pub fn has_room(&self) -> bool {
        self.core().shown.is_empty()
    }

    /// Answers one message of an outside agent. None: it wants no answer.
    pub fn answer_outside(&self, message: Value) -> Answering {
        let core = Arc::clone(self.core());
        let id = message["id"].clone();
        let answering = core.runtime.clone().spawn(answer(core, message));
        Box::pin(async move {
            answering
                .await
                .unwrap_or_else(|_| Some(refusal(&id, "Uncut is closing.")))
        })
    }
}

async fn answer(core: Arc<Core>, mut message: Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let mut params = message["params"].take();
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(VERSION),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "uncut", "version": core.version },
            "instructions": INSTRUCTIONS.trim(),
        }),
        "ping" => route::pong(core.shown.folder()),
        "tools/list" => {
            let mut tools = core.agents.agents.outside_tools().await;
            tools.push(project::described());
            json!({ "tools": tools })
        }
        "tools/call" => call(&core, &mut params).await,
        method => {
            let error = json!({
                "code": UNKNOWN_METHOD,
                "message": format!("Unknown method {method}"),
            });
            return Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

async fn call(core: &Arc<Core>, params: &mut Value) -> Value {
    let arguments = arguments_of(params);
    let name = params["name"].as_str().unwrap_or_default();
    let answer = match name {
        project::TOOL => project::open(core, &arguments).await,
        _ => core.agents.agents.call_from_outside(name, arguments).await,
    };
    answer.to_value()
}

fn arguments_of(params: &mut Value) -> Map<String, Value> {
    match params["arguments"].take() {
        Value::Object(arguments) => arguments,
        _ => Map::new(),
    }
}

/// An error in the words of the protocol, for a message that no project could answer.
pub fn refusal(id: &Value, why: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": REFUSED, "message": why } })
}

/// What a tool says, as its answer.
pub fn tool_answer(id: &Value, text: &str, has_failed: bool) -> Value {
    let mut result = json!({ "content": [{ "type": "text", "text": text }] });
    if has_failed {
        result["isError"] = true.into();
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}
