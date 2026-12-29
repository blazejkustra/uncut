//! What the agents refuse, in the shape of the TypeScript app.

use serde_json::json;
use uncut_protocol::Refusal;

fn refusal(reason: &str, message: impl Into<String>) -> Refusal {
    Refusal {
        details: json!({ "_tag": "AgentError" }),
        ..Refusal::new(reason, message)
    }
}

pub fn no_project() -> Refusal {
    refusal("no-project", "Open a project first.")
}

pub fn project_was_closed() -> Refusal {
    refusal("no-project", "The project was closed.")
}

pub fn no_agent() -> Refusal {
    failed("That agent isn't in this project any more.")
}

pub fn failed(message: impl Into<String>) -> Refusal {
    refusal("failed", message)
}

pub fn busy(message: impl Into<String>) -> Refusal {
    refusal("busy", message)
}

pub fn not_installed(message: impl Into<String>) -> Refusal {
    refusal("not-installed", message)
}

pub fn unknown_turn(message: impl Into<String>) -> Refusal {
    refusal("unknown-turn", message)
}

pub fn overloaded() -> Refusal {
    busy("The agents are still working on what they were asked before. Try again in a moment.")
}

pub fn closing() -> Refusal {
    refusal("failed", "Uncut is closing.")
}
