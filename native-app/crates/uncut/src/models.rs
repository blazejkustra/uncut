//! The models and ways of working that the chat offers, and what the service calls them.

use uncut_protocol::agent::{AgentAccess, AgentEffort, AgentProvider, MODELS, model};
use uncut_ui::agent::{Access, Effort, Model, Provider};

const CLAUDE_DEFAULT: &str = "claude-default";
const CODEX_DEFAULT: &str = "codex-default";

/// Those of each program, and then what the program itself is set to.
pub fn all() -> Vec<Model> {
    let of = |provider: Provider, id: &str, name: &str| {
        let own = MODELS
            .iter()
            .filter(move |it| shown(it.provider) == provider);
        let own = own.map(move |it| Model {
            id: it.id.to_string(),
            name: it.name.to_string(),
            detail: it.detail.to_string(),
            provider,
            is_older: it.is_older,
        });
        let default = Model {
            id: id.to_string(),
            name: name.to_string(),
            detail: "The model it is set to".to_string(),
            provider,
            is_older: false,
        };
        own.chain([default])
    };
    let claude = of(Provider::Claude, CLAUDE_DEFAULT, "Claude Code");
    claude
        .chain(of(Provider::Codex, CODEX_DEFAULT, "Codex"))
        .collect()
}

fn shown(provider: AgentProvider) -> Provider {
    match provider {
        AgentProvider::Claude => Provider::Claude,
        AgentProvider::Codex => Provider::Codex,
    }
}

/// The program that has a model, and the model's id unless its program is to choose.
pub fn chosen(id: &str) -> (AgentProvider, Option<String>) {
    match (id, model(id)) {
        (CODEX_DEFAULT, _) => (AgentProvider::Codex, None),
        ("" | CLAUDE_DEFAULT, _) => (AgentProvider::Claude, None),
        (_, Some(model)) => (model.provider, Some(id.to_string())),
        (_, None) => (AgentProvider::Claude, Some(id.to_string())),
    }
}

/// "Opus 5.6" for the id that a turn has. Nothing where nobody wrote it down.
pub fn name_of(id: Option<&str>) -> String {
    let id = id.unwrap_or_default();
    model(id).map_or(id, |it| it.name).to_string()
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
