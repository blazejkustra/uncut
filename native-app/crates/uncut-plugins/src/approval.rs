//! What allowing a plugin means, and whether the user has.

use std::collections::HashSet;

use indexmap::IndexMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uncut_compat::json::stringify;
use uncut_protocol::{PluginInfo, PluginOrigin, PluginOriginKind, PluginStatus};
use uncut_store::{InstallKind, PluginApproval, PluginInstall, iso_now};

use crate::contributions::{Contributions, Skill};
use crate::discovery::{Broken, Discovery, Plugin};

const HASH_LENGTH: usize = 32;

const SKILLS_ASK: &str = "Its skills are instructions the agent follows when they fit, without \
                          asking you first. With the access you give the agent, a skill can lead \
                          it to run commands and change your files.";
const TRUST: &str = "Allow it only if you trust where it came from.";

/// An approval is for these skills: a plugin whose skills change needs allowing again.
pub fn skills_hash(contributions: &Contributions) -> Option<String> {
    if contributions.skills.is_empty() {
        return None;
    }
    let texts = |skill: &Skill| -> Value {
        [
            &skill.name,
            &skill.title,
            &skill.description,
            &skill.instructions,
        ]
        .into_iter()
        .cloned()
        .collect()
    };
    let all = contributions.skills.iter().map(texts).collect();
    Some(short_hash(&all))
}

fn short_hash(value: &Value) -> String {
    let hash = Sha256::digest(stringify(value));
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    hash[..HASH_LENGTH].to_string()
}

/// The same for as long as an approval of the plugin would say the same.
pub fn fingerprint(plugin: &Plugin) -> String {
    let approval = approval_of(plugin);
    short_hash(&json!([
        plugin.id(),
        approval.dir,
        approval.version,
        approval.command,
        approval.args,
        approval.capabilities,
        approval.skills,
    ]))
}

/// What the user is told before allowing it.
pub fn asks(plugin: &Plugin) -> Vec<String> {
    if plugin.runs() {
        return asks_of_program(plugin);
    }
    let all = &plugin.contributions;
    if all.skills.is_empty() {
        return vec![format!(
            "It doesn't run a program: it only adds {}{}. Allow it if you want them in Uncut.",
            all_of(&kinds_of(all)),
            sandbox_of(all)
        )];
    }
    let what = match all.skills.len() {
        1 => "a skill".to_string(),
        many => format!("{many} skills"),
    };
    let mut asks = vec![format!(
        "It doesn't run a program itself, but it adds {what}. {SKILLS_ASK} {TRUST}"
    )];
    let kinds = kinds_of(all);
    if !kinds.is_empty() {
        asks.push(format!(
            "Its {} are data Uncut reads{}.",
            all_of(&kinds),
            sandbox_of(all)
        ));
    }
    asks
}

fn sandbox_of(all: &Contributions) -> &'static str {
    match all.components.is_empty() {
        true => "",
        false => ", and its components are drawn in a sandbox with no network",
    }
}

/// What a plugin adds as data.
fn kinds_of(all: &Contributions) -> Vec<&'static str> {
    let kinds = [
        ("text looks", all.looks.len()),
        ("components", all.components.len()),
        ("colour looks", all.filters.len()),
        ("effects", all.shaders.len()),
        ("checks", all.rules.len()),
    ];
    let here = kinds.into_iter().filter(|(_, count)| *count > 0);
    here.map(|(name, _)| name).collect()
}

/// "one, two and three"
fn all_of(words: &[&str]) -> String {
    match words {
        [] => "nothing yet".to_string(),
        [one] => (*one).to_string(),
        [others @ .., last] => format!("{} and {last}", others.join(", ")),
    }
}

/// What it asks for when Uncut does its work itself.
pub fn asks_inside(plugin: &Plugin) -> Vec<String> {
    let inside = "It is made by Uncut and works inside it.".to_string();
    [inside].into_iter().chain(says(plugin)).collect()
}

fn says(plugin: &Plugin) -> Option<String> {
    let capabilities = plugin.manifest.capabilities.iter();
    let words: Vec<_> = capabilities.map(|one| in_words(one)).collect();
    (!words.is_empty()).then(|| format!("It says it will {}.", all_of(&words)))
}

fn asks_of_program(plugin: &Plugin) -> Vec<String> {
    let mut asks = vec![if plugin.is_bundled() {
        "It ships with Uncut and runs as a program on this Mac.".to_string()
    } else {
        format!(
            "It runs as a program on this Mac with your rights: it can do anything you can, \
             including reading and changing your files. {TRUST}"
        )
    }];
    asks.extend(says(plugin));
    if !plugin.contributions.skills.is_empty() && !plugin.is_bundled() {
        asks.push(SKILLS_ASK.to_string());
    }
    asks
}

fn in_words(capability: &str) -> &str {
    match capability {
        "network" => "use the network",
        "project:read" => "read your project",
        "project:write" => "suggest changes to your project",
        "media:read" => "read your media files",
        "media:write" => "add media files",
        "process:spawn" => "start other programs",
        "gpu" => "use the graphics card",
        "microphone" => "use the microphone",
        "screen" => "record the screen",
        "api-key" => "use an API key",
        other => other,
    }
}

/// Part of Uncut, or allowed by the user in this folder, with this command and these arguments, at
/// least these capabilities and these skills.
pub fn is_approved(plugin: &Plugin, approval: Option<&PluginApproval>) -> bool {
    plugin.is_bundled() || approval.is_some_and(|approval| covers(approval, plugin))
}

fn covers(approval: &PluginApproval, plugin: &Plugin) -> bool {
    let (command, arguments) = started_as(plugin);
    let skills = skills_hash(&plugin.contributions);
    let mut capabilities = plugin.manifest.capabilities.iter();
    approval.dir == plugin.folder.shown()
        && approval.command == command
        && approval.args == arguments
        && capabilities.all(|one| approval.capabilities.contains(one))
        && (skills.is_none() || approval.skills == skills)
}

fn started_as(plugin: &Plugin) -> (&str, &[String]) {
    let program = plugin.manifest.program.as_ref();
    program.map_or(("", &[]), |program| (&program.command, &program.arguments))
}

/// An approval for the plugin as it is now.
pub fn approval_of(plugin: &Plugin) -> PluginApproval {
    let (command, arguments) = started_as(plugin);
    PluginApproval {
        dir: plugin.folder.shown(),
        version: plugin.manifest.version.clone(),
        command: command.to_string(),
        args: arguments.to_vec(),
        capabilities: plugin.manifest.capabilities.clone(),
        skills: skills_hash(&plugin.contributions),
        approved_at: iso_now(),
    }
}

/// The list that the interface shows.
pub fn infos(
    discovery: &Discovery,
    approvals: &IndexMap<String, PluginApproval>,
    installs: &IndexMap<String, PluginInstall>,
    removable: &HashSet<String>,
) -> Vec<PluginInfo> {
    let mut infos: Vec<_> = discovery
        .plugins
        .iter()
        .map(|plugin| info(plugin, approvals.get(plugin.id())))
        .chain(discovery.broken.iter().map(broken_info))
        .collect();
    for info in &mut infos {
        let install = installs.get(&info.id);
        let install = install.filter(|install| install.dir == info.dir);
        info.origin = install.map(origin);
        info.removable = removable.contains(&info.dir).then_some(true);
    }
    infos
}

fn info(plugin: &Plugin, approval: Option<&PluginApproval>) -> PluginInfo {
    let manifest = &plugin.manifest;
    let is_ready = is_approved(plugin, approval);
    PluginInfo {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: Some(manifest.version.clone()),
        description: manifest.description.clone(),
        source: plugin.source,
        dir: plugin.folder.shown(),
        status: status(is_ready),
        capabilities: manifest.capabilities.clone(),
        asks: asks(plugin),
        tools: plugin.tools.iter().map(|tool| tool.name.clone()).collect(),
        warnings: plugin.warnings.clone(),
        problem: None,
        origin: None,
        removable: None,
        contributes: plugin.contributions.names(),
        skills_hash: skills_hash(&plugin.contributions),
        author: manifest.author.clone(),
        runs: Some(plugin.runs()),
        command: command_of(plugin),
        fingerprint: Some(fingerprint(plugin)),
        icon: plugin.icon.clone(),
    }
}

fn command_of(plugin: &Plugin) -> Option<Vec<String>> {
    let program = plugin.manifest.program.as_ref()?;
    let command = [&program.command].into_iter().chain(&program.arguments);
    Some(command.cloned().collect())
}

pub(crate) fn status(is_ready: bool) -> PluginStatus {
    if is_ready {
        PluginStatus::Ready
    } else {
        PluginStatus::NeedsApproval
    }
}

fn broken_info(broken: &Broken) -> PluginInfo {
    let folder = broken.folder.name();
    PluginInfo {
        id: broken.id.clone().unwrap_or_else(|| folder.clone()),
        name: broken.name.clone().unwrap_or(folder),
        version: None,
        description: None,
        source: broken.source,
        dir: broken.folder.shown(),
        status: PluginStatus::Broken,
        capabilities: Vec::new(),
        asks: Vec::new(),
        tools: Vec::new(),
        warnings: Vec::new(),
        problem: Some(broken.problem.clone()),
        origin: None,
        removable: None,
        contributes: None,
        skills_hash: None,
        author: None,
        runs: None,
        command: None,
        fingerprint: None,
        icon: None,
    }
}

fn origin(install: &PluginInstall) -> PluginOrigin {
    PluginOrigin {
        kind: match install.kind {
            InstallKind::Folder => PluginOriginKind::Folder,
            InstallKind::Git => PluginOriginKind::Git,
            InstallKind::Catalog => PluginOriginKind::Catalog,
        },
        source: install.source.clone(),
        git_ref: install.git_ref.clone(),
        commit: install.commit.clone(),
    }
}

/// Why its tools can't be called, for the agent.
pub fn refusal(plugin: &Plugin, approval: Option<&PluginApproval>) -> Option<String> {
    if is_approved(plugin, approval) {
        return None;
    }
    let changed = match approval {
        Some(_) => {
            " It changed since the user allowed it (another folder or command, other skills, or \
             it asks for more), so it needs allowing again."
        }
        None => "",
    };
    Some(format!(
        "{} ({}) isn't allowed to run yet.{changed} The user has to allow it first: Uncut > \
         Settings…, the Capture step, Plugins, Allow. Ask them to, and say it runs as a program on \
         their Mac with their rights. Don't retry until they have.",
        plugin.name(),
        plugin.id()
    ))
}
