//! `codex app-server`: JSON-RPC in lines. One for each chat, with Codex's conversation (a thread)
//! in it.

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use uncut_compat::text::trim;
use uncut_protocol::agent::AgentImage;

use crate::js::{patterns, text_at};
use crate::permissions::Access;

/// Marks a conversation of Codex among the saved ones.
pub const CONVERSATION: &str = "codex:";

patterns! {
    SHELL_CALL = r"(?s)^(?:\S*/)?(?:ba|z)?sh\s+-l?c\s+(.+)$";
}

/// Uncut's side of the connection.
#[derive(Debug, Default)]
pub struct Link {
    last_number: u64,
    asked: HashMap<u64, Asked>,
    pub thread: Option<String>,
    pub turn: Option<String>,
    /// Its items that have started and not ended.
    pub items: HashMap<String, Value>,
    /// When its full usage window opens again, in seconds since 1970.
    pub resets_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Initialize,
    Resume,
    Start,
    /// To work on a message of this turn of Uncut.
    Turn(String),
    Interrupt,
}

impl Link {
    pub fn ask(&mut self, what: Asked, method: &str, params: Value) -> Value {
        self.last_number += 1;
        self.asked.insert(self.last_number, what);
        json!({ "id": self.last_number, "method": method, "params": params })
    }

    pub fn answered(&mut self, message: &Value) -> Option<Asked> {
        self.asked.remove(&message["id"].as_u64()?)
    }

    /// None when there is nothing to interrupt.
    pub fn interrupt(&mut self) -> Option<Value> {
        let params = json!({ "threadId": self.thread.as_ref()?, "turnId": self.turn.as_ref()? });
        Some(self.ask(Asked::Interrupt, "turn/interrupt", params))
    }
}

/// Look only reads in a sandbox and is never asked anything. Ask first is asked about every command
/// Codex doesn't trust, Auto only for what goes beyond the project.
fn policy(access: Access) -> (&'static str, &'static str) {
    match access {
        Access::Look => ("read-only", "never"),
        Access::Ask => ("workspace-write", "untrusted"),
        Access::Auto => ("workspace-write", "on-request"),
    }
}

/// What a conversation is started or resumed with.
pub fn thread(
    folder: &str,
    access: Access,
    model: Option<&str>,
    prompt: &str,
    tools: Value,
) -> Map<String, Value> {
    let (sandbox, approval) = policy(access);
    let mut thread = Map::new();
    let mut put = |key: &str, value: Value| thread.insert(key.to_string(), value);
    put("cwd", folder.into());
    put("sandbox", sandbox.into());
    put("approvalPolicy", approval.into());
    if let Some(model) = model {
        put("model", model.into());
    }
    put("developerInstructions", prompt.into());
    put("config", tools);
    thread
}

pub fn message(text: &str, images: &[AgentImage]) -> Value {
    let images = images.iter().map(|image| {
        let address = format!("data:{};base64,{}", image.mime_type.name(), image.data);
        json!({ "type": "image", "url": address })
    });
    let text = json!({ "type": "text", "text": text, "text_elements": [] });
    images.chain([text]).collect()
}

/// Without the login shell that Codex puts around it.
pub fn command(command: &Value) -> String {
    let command = trim(command.as_str().unwrap_or_default());
    let Some(inner) = SHELL_CALL.captures(command) else {
        return command.to_string();
    };
    let inner = trim(&inner[1]);
    let is_quoted =
        |quote: char| inner.len() > 1 && inner.starts_with(quote) && inner.ends_with(quote);
    match is_quoted('\'') || is_quoted('"') {
        true => inner[1..inner.len() - 1].to_string(),
        false => inner.to_string(),
    }
}

/// The files a change of Codex touches, each once.
pub fn changed_files(change: &Value) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for file in change["changes"].as_array().into_iter().flatten() {
        if let Some(path) = file["path"].as_str()
            && !files.iter().any(|known| known == path)
        {
            files.push(path.to_string());
        }
    }
    files
}

/// An item as a step with a tool, named as Claude Code names it. None for what is no step.
pub fn as_step(item: &Value) -> Option<(String, Value)> {
    Some(match text_at(item, "type") {
        "mcpToolCall" => {
            let (server, tool) = (text_at(item, "server"), text_at(item, "tool"));
            let arguments = item["arguments"]
                .is_object()
                .then(|| item["arguments"].clone());
            let tool = match server == "uncut" {
                true => tool.to_string(),
                false => format!("{server}:{tool}"),
            };
            (tool, arguments.unwrap_or_else(|| json!({})))
        }
        "commandExecution" => (
            "Bash".to_string(),
            json!({ "command": command(&item["command"]) }),
        ),
        "fileChange" => {
            let input = match changed_files(item).first() {
                Some(file) => json!({ "file_path": file }),
                None => json!({}),
            };
            ("Edit".to_string(), input)
        }
        "webSearch" => (
            "WebSearch".to_string(),
            json!({ "query": text_at(item, "query") }),
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_around_a_command_goes() {
        let inner = |text: &str| command(&text.into());
        assert_eq!(inner("/bin/zsh -lc 'ls media'"), "ls media");
        assert_eq!(inner("bash -c \"rm -rf x\""), "rm -rf x");
        assert_eq!(inner("sh -c ls"), "ls");
        assert_eq!(inner("ls -c 'x'"), "ls -c 'x'");
    }

    #[test]
    fn nothing_is_interrupted_before_a_turn_has_started() {
        let mut link = Link::default();
        assert_eq!(link.interrupt(), None);
        (link.thread, link.turn) = (Some("t".into()), Some("u".into()));
        let message = link.interrupt().unwrap();
        assert_eq!(message["params"], json!({ "threadId": "t", "turnId": "u" }));
        assert_eq!(link.answered(&json!({ "id": 1 })), Some(Asked::Interrupt));
        assert_eq!(link.answered(&json!({ "id": 1 })), None);
    }
}
