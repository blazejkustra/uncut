//! Which model a turn asks for.

use uncut_protocol::agent::{AgentProvider, model};

use crate::environment::Variables;

/// The chosen model when the provider has it. None: the program's own default.
pub fn chosen(asked: Option<&str>, provider: AgentProvider, own: &Variables) -> Option<String> {
    let asked = asked.and_then(model);
    let asked = asked.filter(|model| model.provider == provider);
    let default = || match provider {
        AgentProvider::Claude => own
            .text("UNCUT_AGENT_MODEL")
            .filter(|model| !model.is_empty()),
        AgentProvider::Codex => None,
    };
    asked
        .map(|model| model.id)
        .or_else(default)
        .map(str::to_string)
}
