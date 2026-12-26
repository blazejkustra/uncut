//! The models a chat offers.

use uncut_protocol::agent::AgentProvider;

use crate::environment::Variables;

const MODELS: [(&str, AgentProvider); 7] = [
    ("claude-opus-5-5", AgentProvider::Claude),
    ("claude-sonnet-5-5", AgentProvider::Claude),
    ("claude-fable-5-1", AgentProvider::Claude),
    ("claude-haiku-5-5", AgentProvider::Claude),
    ("gpt-6.1-sol", AgentProvider::Codex),
    ("gpt-6-astra", AgentProvider::Codex),
    ("gpt-6-luna", AgentProvider::Codex),
];

/// The chosen model when the provider has it. None: the program's own default.
pub fn chosen(asked: Option<&str>, provider: AgentProvider, own: &Variables) -> Option<String> {
    let asked = asked.filter(|asked| MODELS.contains(&(asked, provider)));
    let default = || match provider {
        AgentProvider::Claude => own
            .text("UNCUT_AGENT_MODEL")
            .filter(|model| !model.is_empty()),
        AgentProvider::Codex => None,
    };
    asked.or_else(default).map(str::to_string)
}
