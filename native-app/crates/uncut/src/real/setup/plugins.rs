//! The plugins of the service and its catalog as one list.

use uncut_protocol::{
    ApprovePlugin, Catalog, CatalogEntry, Contributes, PluginInfo, PluginOrigin, PluginSource,
    PluginStatus,
};
use uncut_ui::setup::{Plugin, PluginState, Terms};

pub fn all(here: &[PluginInfo], catalog: &Catalog) -> Vec<Plugin> {
    let is_here = |id: &str| here.iter().any(|it| it.id == id && !is_bundled(it));
    let offered = catalog.plugins.iter().filter(|it| !is_here(&it.id));
    here.iter().map(plugin).chain(offered.map(offer)).collect()
}

fn is_bundled(plugin: &PluginInfo) -> bool {
    matches!(plugin.source, PluginSource::Bundled)
}

fn state(plugin: &PluginInfo) -> PluginState {
    match plugin.status {
        PluginStatus::Broken => {
            let unknown = || "Its files can't be read.".to_string();
            PluginState::Broken(plugin.problem.clone().unwrap_or_else(unknown))
        }
        _ if is_bundled(plugin) => PluginState::BuiltIn,
        PluginStatus::Ready => PluginState::On,
        PluginStatus::NeedsApproval => PluginState::Off,
    }
}

fn plugin(plugin: &PluginInfo) -> Plugin {
    Plugin {
        id: plugin.id.clone(),
        name: plugin.name.clone(),
        author: plugin.author.clone().unwrap_or_default(),
        version: plugin.version.clone().unwrap_or_default(),
        about: about(
            &plugin.id,
            plugin.description.as_deref().unwrap_or_default(),
        ),
        state: state(plugin),
        terms: Terms {
            asks: plugin.asks.clone(),
            command: plugin.command.clone().unwrap_or_default(),
            capabilities: plugin.capabilities.clone(),
            skills: skills(plugin.contributes.as_ref()),
            tools: plugin.tools.clone(),
            warnings: plugin.warnings.clone(),
            folder: plugin.dir.clone(),
            from: plugin.origin.as_ref().map(origin),
            skills_hash: plugin.skills_hash.clone(),
            fingerprint: plugin.fingerprint.clone(),
        },
    }
}

fn skills(contributes: Option<&Contributes>) -> Vec<String> {
    let skills = contributes.and_then(|it| it.skills.clone());
    skills.unwrap_or_default()
}

fn origin(origin: &PluginOrigin) -> String {
    let branch = origin.git_ref.iter().map(|it| format!(", branch {it}"));
    let commit = origin.commit.iter().map(|it| format!(", commit {it}"));
    let more: String = branch.chain(commit).collect();
    format!("{}{more}", origin.source)
}

/// Its own description speaks to people who write plugins, in a file that the TypeScript app shares.
const EXAMPLE: (&str, &str) = (
    "uncut.example-kit",
    "A text look, a component, a skill and an effect to try out, or to start your own plugin from.",
);

fn about(id: &str, description: &str) -> String {
    match id == EXAMPLE.0 {
        true => EXAMPLE.1.to_string(),
        false => description.to_string(),
    }
}

fn offer(entry: &CatalogEntry) -> Plugin {
    Plugin {
        id: entry.id.clone(),
        name: entry.name.clone(),
        author: entry.author.clone().unwrap_or_default(),
        version: entry.version.clone(),
        about: about(&entry.id, &entry.description),
        state: PluginState::Offered,
        terms: Terms {
            asks: entry.asks.clone().unwrap_or_default(),
            capabilities: entry.capabilities.clone(),
            skills: skills(entry.contributes.as_ref()),
            tools: entry.tools.clone(),
            ..Terms::default()
        },
    }
}

/// The yes as the service checks it: for what was shown, not for what is there by now.
pub fn approval(id: String, terms: Terms) -> ApprovePlugin {
    ApprovePlugin {
        id,
        dir: terms.folder,
        capabilities: terms.capabilities,
        skills: terms.skills_hash,
        fingerprint: terms.fingerprint,
    }
}
