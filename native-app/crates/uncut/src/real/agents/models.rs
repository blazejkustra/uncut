//! The models and ways of working that the chat offers, and what the service calls them.

use uncut_protocol::agent::{AgentAccess, AgentEffort, AgentProvider};
use uncut_ui::agent::{Access, Effort, Model, Provider};

const CLAUDE_DEFAULT: &str = "claude-default";
const CODEX_DEFAULT: &str = "codex-default";

const OFFERED: [(&str, &str, &str, Provider); 9] = [
    (
        "claude-opus-5-5",
        "Opus 5.5",
        "Most capable",
        Provider::Claude,
    ),
    (
        "claude-sonnet-5-5",
        "Sonnet 5.5",
        "Fast and capable",
        Provider::Claude,
    ),
    (
        "claude-fable-5-1",
        "Fable 5.1",
        "Creative",
        Provider::Claude,
    ),
    ("claude-haiku-5-5", "Haiku 5.5", "Fastest", Provider::Claude),
    (
        CLAUDE_DEFAULT,
        "Claude Code",
        "The model it is set to",
        Provider::Claude,
    ),
    (
        "gpt-6.1-sol",
        "GPT-6.1 Sol",
        "Everyday work",
        Provider::Codex,
    ),
    (
        "gpt-6-astra",
        "GPT-6 Astra",
        "Most capable",
        Provider::Codex,
    ),
    (
        "gpt-6-luna",
        "GPT-6 Luna",
        "Fast and affordable",
        Provider::Codex,
    ),
    (
        CODEX_DEFAULT,
        "Codex",
        "The model it is set to",
        Provider::Codex,
    ),
];

pub fn all() -> Vec<Model> {
    let models = OFFERED.iter().map(|(id, name, detail, provider)| Model {
        id: id.to_string(),
        name: name.to_string(),
        detail: detail.to_string(),
        provider: *provider,
    });
    models.collect()
}

/// The program that has a model, and the model's id unless its program is to choose.
pub fn chosen(id: &str) -> (AgentProvider, Option<String>) {
    let known = OFFERED.iter().find(|it| it.0 == id);
    let provider = match known.map(|it| it.3) {
        Some(Provider::Codex) => AgentProvider::Codex,
        _ => AgentProvider::Claude,
    };
    let is_default = matches!(id, "" | CLAUDE_DEFAULT | CODEX_DEFAULT);
    (provider, (!is_default).then(|| id.to_string()))
}

/// "Opus 5.5" for the id that a turn has. Nothing where nobody wrote it down.
pub fn name_of(id: Option<&str>) -> String {
    let id = id.unwrap_or_default();
    let known = OFFERED.iter().find(|it| it.0 == id);
    known.map_or(id, |it| it.1).to_string()
}

pub fn effort(effort: Effort) -> AgentEffort {
    match effort {
        Effort::Low => AgentEffort::Low,
        Effort::Medium => AgentEffort::Medium,
        Effort::High => AgentEffort::High,
        Effort::Max => AgentEffort::Max,
    }
}

pub fn access(access: Access) -> AgentAccess {
    match access {
        Access::Look => AgentAccess::Look,
        Access::Ask => AgentAccess::Ask,
        Access::Auto => AgentAccess::Auto,
    }
}
