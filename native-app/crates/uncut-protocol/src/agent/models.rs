//! The models a chat offers. This is the only list of them.

use super::AgentProvider;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentModel {
    pub id: &'static str,
    pub name: &'static str,
    /// What it is good for.
    pub detail: &'static str,
    pub provider: AgentProvider,
    /// Newer ones take its place. A project that chose it goes on with it.
    pub is_older: bool,
    /// Dollars for a million tokens that go into the memory of an hour, at the service's price.
    pub dollars_to_remember: Option<f64>,
}

const fn claude(
    id: &'static str,
    name: &'static str,
    detail: &'static str,
    dollars_to_remember: f64,
) -> AgentModel {
    AgentModel {
        id,
        name,
        detail,
        provider: AgentProvider::Claude,
        is_older: false,
        dollars_to_remember: Some(dollars_to_remember),
    }
}

const fn codex(id: &'static str, name: &'static str, detail: &'static str) -> AgentModel {
    AgentModel {
        id,
        name,
        detail,
        provider: AgentProvider::Codex,
        is_older: false,
        dollars_to_remember: None,
    }
}

const fn older(model: AgentModel) -> AgentModel {
    AgentModel {
        is_older: true,
        ..model
    }
}

/// The first is the one a new project begins with. Codex names its own as version 0.170 does.
pub const MODELS: [AgentModel; 13] = [
    claude("claude-opus-5-6", "Opus 5.6", "Most capable", 8.0),
    claude("claude-sonnet-5-6", "Sonnet 5.6", "Fast and capable", 4.0),
    claude("claude-fable-5-2", "Fable 5.2", "Creative", 16.0),
    claude("claude-haiku-5-5", "Haiku 5.5", "Fastest", 1.0),
    older(claude("claude-opus-5-5", "Opus 5.5", "Before 5.6", 8.0)),
    older(claude("claude-sonnet-5-5", "Sonnet 5.5", "Before 5.6", 4.0)),
    older(claude("claude-fable-5-1", "Fable 5.1", "Before 5.2", 20.0)),
    codex("gpt-6.2-sol", "GPT-6.2 Sol", "Everyday work"),
    codex("gpt-6.2-astra", "GPT-6.2 Astra", "Most capable"),
    codex("gpt-6.1-terra", "GPT-6.1 Terra", "Good with pictures"),
    codex("gpt-6-luna", "GPT-6 Luna", "Fast and affordable"),
    older(codex("gpt-6.1-sol", "GPT-6.1 Sol", "Before 6.2")),
    older(codex("gpt-6-astra", "GPT-6 Astra", "Before 6.2")),
];

pub fn model(id: &str) -> Option<&'static AgentModel> {
    MODELS.iter().find(|model| model.id == id)
}
