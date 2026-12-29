//! The plugins of the service and its catalog as one list.

use uncut_protocol::{
    ApprovePlugin, Catalog, CatalogEntry, Contributes, PluginInfo, PluginOrigin, PluginSource,
    PluginStatus,
};
use uncut_ui::setup::{Adds, Plugin, PluginState, Program, SetupState, Terms};

pub fn all(here: &[PluginInfo], catalog: &Catalog) -> Vec<Plugin> {
    let is_here = |id: &str| here.iter().any(|it| it.id == id && !is_bundled(it));
    let offered = catalog.plugins.iter().filter(|it| !is_here(&it.id));
    here.iter().map(plugin).chain(offered.map(offer)).collect()
}

/// Lists the programs that the plugins need, and says which of them have to be looked for.
pub fn follow_programs(state: &mut SetupState) -> Vec<&'static str> {
    let mut new = Vec::new();
    for plugin in &state.plugins {
        let Some(program) = Program::of_plugin(&plugin.id) else {
            continue;
        };
        let is_listed = state.programs.iter().any(|it| it.id == program.id);
        if plugin.state != PluginState::On {
            state.programs.retain(|it| it.id != program.id);
        } else if !is_listed {
            new.push(program.id);
            state.programs.push(program);
        }
    }
    new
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
        icon: plugin.icon.clone(),
        state: state(plugin),
        terms: Terms {
            asks: plugin.asks.clone(),
            command: plugin.command.clone().unwrap_or_default(),
            capabilities: plugin.capabilities.clone(),
            adds: adds(plugin.contributes.as_ref(), &plugin.tools),
            warnings: plugin.warnings.clone(),
            folder: plugin.dir.clone(),
            from: plugin.origin.as_ref().map(origin),
            skills_hash: plugin.skills_hash.clone(),
            fingerprint: plugin.fingerprint.clone(),
        },
    }
}

fn adds(contributes: Option<&Contributes>, tools: &[String]) -> Vec<(Adds, Vec<String>)> {
    let data = contributes.cloned().map(|it| {
        [
            (Adds::TextLooks, it.looks),
            (Adds::Components, it.components),
            (Adds::ColourLooks, it.filters.unwrap_or_default()),
            (Adds::Effects, it.shaders.unwrap_or_default()),
            (Adds::Checks, it.rules),
            (Adds::Skills, it.skills.unwrap_or_default()),
        ]
    });
    let all = data.into_iter().flatten();
    all.chain([(Adds::Tools, tools.to_vec())])
        .filter(|(_, names)| !names.is_empty())
        .collect()
}

fn origin(origin: &PluginOrigin) -> String {
    let branch = origin.git_ref.iter().map(|it| format!(", branch {it}"));
    let commit = origin.commit.iter().map(|it| format!(", commit {it}"));
    let more: String = branch.chain(commit).collect();
    format!("{}{more}", origin.source)
}

/// Their own descriptions speak to people who write plugins, in files that the TypeScript app
/// shares.
const IN_PLAIN_WORDS: [(&str, &str); 5] = [
    (
        "argent.capture",
        "Records simulators, emulators and phones, with the Argent that you install yourself.",
    ),
    (
        "uncut.example-kit",
        "A text look, a component, a skill and an effect to try out, or to start your own plugin from.",
    ),
    (
        "taste.extra",
        "A soft card for short lines, a corner sticker, and two checks: a proper ending and no empty marketing words.",
    ),
    (
        "uncut.link-import",
        "Brings in a video or a sound from its link with yt-dlp, which you install yourself. You need the rights to what you bring in.",
    ),
    (
        "typegpu.effects",
        "Four effects for your footage: water ripples, split colours, printed dots and an old TV screen.",
    ),
];

fn about(id: &str, description: &str) -> String {
    let plain = IN_PLAIN_WORDS.iter().find(|it| it.0 == id);
    plain.map_or(description, |it| it.1).to_string()
}

fn offer(entry: &CatalogEntry) -> Plugin {
    Plugin {
        id: entry.id.clone(),
        name: entry.name.clone(),
        author: entry.author.clone().unwrap_or_default(),
        version: entry.version.clone(),
        about: about(&entry.id, &entry.description),
        icon: entry.icon.clone(),
        state: PluginState::Offered,
        terms: Terms {
            asks: entry.asks.clone().unwrap_or_default(),
            capabilities: entry.capabilities.clone(),
            adds: adds(entry.contributes.as_ref(), &entry.tools),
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
