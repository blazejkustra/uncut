//! Every plugin Uncut has found, what the user allowed, and calls to their tools.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Value, json};
use uncut_protocol::{
    ApprovePlugin, Catalog, CatalogEntry, GeneratorChoice, InstallPlugin, PluginInfo,
    PluginInstalled, PluginSource,
};
use uncut_store::{InstallKind, PluginApproval, PluginInstall, Settings, iso_now};

use crate::approval::{
    approval_of, asks, asks_inside, fingerprint, infos, is_approved, refusal, skills_hash, status,
};
use crate::contributions::{Contributions, Reserved, Rule, Skill};
use crate::discovery::{Broken, Discovery, Place, Plugin, Root, Tool, discover};
use crate::folder::Folder;
use crate::host::{Allowed, Around, Call, Host, PluginResult, Spec, Surroundings, context};
use crate::install::{self, Git, InstallError, InstallReason, Installer, Prepared, Source, Wanted};
use crate::shipped;

/// Of a plugin's own check of the project.
const LONGEST_CHECK: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginReason {
    UnknownPlugin,
    Broken,
    Bundled,
    /// It isn't what the user was shown any more.
    Changed,
    Io,
    Invalid,
    ReplacesBundled,
    NotRemovable,
}

impl PluginReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownPlugin => "unknown-plugin",
            Self::Broken => "broken",
            Self::Bundled => "bundled",
            Self::Changed => "changed",
            Self::Io => "io",
            Self::Invalid => "invalid",
            Self::ReplacesBundled => "replaces-bundled",
            Self::NotRemovable => "not-removable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct PluginError {
    pub reason: PluginReason,
    pub message: String,
}

impl PluginError {
    pub fn new(reason: PluginReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }

    fn unknown(id: &str) -> Self {
        Self::new(
            PluginReason::UnknownPlugin,
            format!("There's no plugin {id}."),
        )
    }
}

impl From<InstallError> for PluginError {
    fn from(error: InstallError) -> Self {
        let reason = match error.reason {
            InstallReason::Invalid => PluginReason::Invalid,
            InstallReason::ReplacesBundled => PluginReason::ReplacesBundled,
            InstallReason::Io => PluginReason::Io,
        };
        Self::new(reason, error.message)
    }
}

/// Where plugins are looked for.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// Folders of plugins that come before the others.
    pub extra: Vec<PathBuf>,
    /// In place of the plugins inside this program.
    pub bundled: Option<PathBuf>,
    /// In place of the catalog inside this program.
    pub catalog: Option<PathBuf>,
}

/// Asked before each start of a program, since the login shell may have to be asked first.
pub type AskVariables =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Vec<(String, OsString)>> + Send>> + Send + Sync>;

pub struct Start {
    /// Of the app: its settings, and the plugins the user installed.
    pub data_folder: PathBuf,
    pub places: Places,
    pub reserved: Reserved,
    /// The variables of plugins. No key may be among them.
    pub variables: AskVariables,
    /// Skills to leave out, by name.
    pub skills_off: Vec<String>,
}

/// The work of a plugin that is part of Uncut, in place of a program.
pub trait Provider: Send + Sync {
    fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = PluginResult> + Send>>;

    /// What a dynamic option of its generators offers right now.
    fn choices(&self, _option: &str) -> Option<Vec<GeneratorChoice>> {
        None
    }
}

pub struct Plugins {
    settings: Settings,
    roots: Vec<Root>,
    catalog: Root,
    /// Where installed plugins go.
    installed: PathBuf,
    reserved: Reserved,
    variables: AskVariables,
    skills_off: Vec<String>,
    host: Host,
    providers: Mutex<HashMap<String, Arc<dyn Provider>>>,
    /// None until the first look.
    found: Mutex<Option<Arc<Discovery>>>,
    looking: tokio::sync::Mutex<()>,
    /// Their calls are refused until the new copy is in its place.
    installing: Mutex<HashSet<String>>,
    /// Installs and removals rename folders, one at a time.
    changing: tokio::sync::Mutex<()>,
    reported: Mutex<HashSet<String>>,
}

/// Who answered a call.
#[derive(Clone, Debug, PartialEq)]
pub struct Called {
    pub plugin: Arc<Plugin>,
    pub result: PluginResult,
}

/// What Uncut itself calls a plugin with.
#[derive(Clone, Default)]
pub struct OwnCall {
    pub call: Call,
    pub project: Option<PathBuf>,
}

impl Plugins {
    /// Looks at nothing yet.
    pub fn new(start: Start) -> Self {
        let installed = start.data_folder.join("plugins");
        let of_user = start.places.extra.into_iter().chain([installed.clone()]);
        let mut roots: Vec<_> = of_user
            .map(|folder| Root {
                source: PluginSource::User,
                place: Place::Below(folder),
            })
            .collect();
        roots.push(Root {
            source: PluginSource::Bundled,
            place: start
                .places
                .bundled
                .map_or_else(|| Place::These(shipped::bundled()), Place::Below),
        });
        let catalog = Root {
            source: PluginSource::User,
            place: start
                .places
                .catalog
                .map_or_else(|| Place::These(shipped::catalog()), Place::Below),
        };
        let variables = Arc::clone(&start.variables);
        let kit_folder = start.data_folder.join("plugin-sdk");
        let around: Around = Arc::new(move || {
            let (asked, kit_folder) = (variables(), kit_folder.clone());
            Box::pin(async move {
                Surroundings {
                    variables: asked.await,
                    kit_folder,
                }
            })
        });
        Self {
            settings: Settings::in_folder(&start.data_folder),
            roots,
            catalog,
            installed,
            reserved: start.reserved,
            variables: start.variables,
            skills_off: start.skills_off,
            host: Host::new(around),
            providers: Mutex::default(),
            found: Mutex::default(),
            looking: tokio::sync::Mutex::default(),
            installing: Mutex::default(),
            changing: tokio::sync::Mutex::default(),
            reported: Mutex::default(),
        }
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Does the work of the plugin `id` that comes with Uncut.
    pub fn provide(&self, id: &str, provider: Arc<dyn Provider>) {
        lock(&self.providers).insert(id.to_string(), provider);
    }

    pub fn provided_choices(&self, id: &str, option: &str) -> Option<Vec<GeneratorChoice>> {
        let provider = lock(&self.providers).get(id).cloned();
        provider?.choices(option)
    }

    /// Whether something here does the work of this plugin.
    pub fn has_worker(&self, plugin: &Plugin) -> bool {
        plugin.folder.path().is_some() || lock(&self.providers).contains_key(plugin.id())
    }

    /// Looks through the folders again, and stops the plugins that went away, start in another way
    /// or lost their approval.
    pub async fn refresh(&self) -> Arc<Discovery> {
        let _looking = self.looking.lock().await;
        let is_first = lock(&self.found).is_none();
        let (roots, reserved) = (self.roots.clone(), self.reserved.clone());
        let installed = is_first.then(|| self.installed.clone());
        let looked = tokio::task::spawn_blocking(move || {
            if let Some(installed) = installed {
                install::sweep(&installed);
            }
            discover(&roots, &reserved)
        });
        let found = Arc::new(looked.await.unwrap_or_default());
        *lock(&self.found) = Some(Arc::clone(&found));
        self.report(&found.broken);
        let approvals = self.settings.plugin_approvals();
        let keep = found.plugins.iter().filter_map(|plugin| {
            let is_kept = is_approved(plugin, approvals.get(plugin.id()));
            let spec = spec_of(plugin).filter(|_| is_kept)?;
            Some((spec.id.clone(), spec))
        });
        self.host.retain(&keep.collect()).await;
        found
    }

    fn report(&self, broken: &[Broken]) {
        for broken in broken {
            let line = format!("{}: {}", broken.folder.shown(), broken.problem);
            if lock(&self.reported).insert(line.clone()) {
                tracing::warn!("a plugin is skipped: {line}");
            }
        }
    }

    /// As of the last look.
    async fn found(&self) -> Arc<Discovery> {
        let found = lock(&self.found).clone();
        match found {
            Some(found) => found,
            None => self.refresh().await,
        }
    }

    pub async fn list(&self) -> Vec<PluginInfo> {
        let found = self.refresh().await;
        self.infos(&found)
    }

    fn infos(&self, found: &Discovery) -> Vec<PluginInfo> {
        let of_user = |source: PluginSource| source == PluginSource::User;
        let plugins = found.plugins.iter();
        let plugins = plugins.filter(|plugin| of_user(plugin.source));
        let broken = found.broken.iter();
        let broken = broken.filter(|broken| of_user(broken.source));
        let folders = plugins
            .map(|plugin| &plugin.folder)
            .chain(broken.map(|broken| &broken.folder));
        let removable = folders.filter(|folder| install::is_removable(&self.installed, folder));
        let mut infos = infos(
            found,
            &self.settings.plugin_approvals(),
            &self.settings.plugin_installs(),
            &removable.map(Folder::shown).collect(),
        );
        for plugin in found
            .plugins
            .iter()
            .filter(|plugin| self.is_done_here(plugin))
        {
            let mut infos = infos.iter_mut();
            if let Some(info) = infos.find(|info| info.dir == plugin.folder.shown()) {
                info.asks = asks_inside(plugin);
                info.command = None;
            }
        }
        infos
    }

    /// Whether it was added from the catalog and Uncut does its work itself, in place of the
    /// program that its manifest names.
    fn is_done_here(&self, plugin: &Plugin) -> bool {
        let installs = self.settings.plugin_installs();
        let install = installs.get(plugin.id());
        let is_ours = install.is_some_and(|install| {
            install.kind == InstallKind::Catalog && install.dir == plugin.folder.shown()
        });
        is_ours && lock(&self.providers).contains_key(plugin.id())
    }

    async fn find(&self, id: &str) -> Result<(Arc<Discovery>, Plugin), PluginError> {
        let found = self.refresh().await;
        if let Some(plugin) = found.plugins.iter().find(|plugin| plugin.id() == id) {
            let plugin = plugin.clone();
            return Ok((found, plugin));
        }
        Err(match broken(&found, id) {
            Some(message) => PluginError::new(PluginReason::Broken, message),
            None => PluginError::unknown(id),
        })
    }

    /// Only for what the user was shown: the same folder, program, version and skills, and nothing
    /// asked for beyond it.
    pub async fn approve(&self, shown: &ApprovePlugin) -> Result<Vec<PluginInfo>, PluginError> {
        let (found, plugin) = self.find(&shown.id).await?;
        let skills = skills_hash(&plugin.contributions);
        let asks_for_more = plugin
            .manifest
            .capabilities
            .iter()
            .any(|one| !shown.capabilities.contains(one));
        if plugin.folder.shown() != shown.dir
            || asks_for_more
            || (skills.is_some() && shown.skills != skills)
            || shown.fingerprint != Some(fingerprint(&plugin))
        {
            return Err(PluginError::new(
                PluginReason::Changed,
                format!(
                    "{} changed since it was shown (another folder, other skills, or it asks for \
                     more). Look at it again before allowing it.",
                    plugin.name()
                ),
            ));
        }
        if !plugin.is_bundled() {
            self.allow(&plugin)?;
        }
        Ok(self.infos(&found))
    }

    fn allow(&self, plugin: &Plugin) -> Result<(), PluginError> {
        let approval = approval_of(plugin);
        let saved = self
            .settings
            .set_plugin_approval(plugin.id(), Some(&approval));
        saved.map_err(|error| {
            let what = format!("Couldn't save that {} is allowed", plugin.name());
            cannot(what, error)
        })
    }

    pub async fn is_allowed(&self, id: &str) -> bool {
        self.allowed().await.iter().any(|plugin| plugin.id() == id)
    }

    pub async fn revoke(&self, id: &str) -> Result<Vec<PluginInfo>, PluginError> {
        let (found, plugin) = self.find(id).await?;
        if plugin.is_bundled() {
            return Err(PluginError::new(
                PluginReason::Bundled,
                format!("{} ships with Uncut and is always allowed.", plugin.name()),
            ));
        }
        let saved = self.settings.set_plugin_approval(id, None);
        self.host.stop(id).await;
        saved.map_err(|error| {
            let what = format!("Couldn't save that {} is no longer allowed", plugin.name());
            cannot(what, error)
        })?;
        Ok(self.infos(&found))
    }

    pub async fn install(&self, asked: InstallPlugin) -> Result<PluginInstalled, PluginError> {
        let _changing = self.changing.lock().await;
        let wanted = Wanted {
            source: asked.source,
            branch: asked.git_ref,
            may_replace_bundled: asked.replace_bundled.unwrap_or_default(),
        };
        let prepared = self.installer().await.prepare(&wanted).await?;
        let kind = match prepared.source {
            Source::Folder(_) => InstallKind::Folder,
            Source::Git(_) => InstallKind::Git,
        };
        self.put_in_place(prepared, kind).await
    }

    async fn installer(&self) -> Installer {
        let variables = (self.variables)().await;
        let around = Surroundings {
            variables: variables.clone(),
            kit_folder: PathBuf::new(),
        };
        Installer {
            git: around.find("git").map(|git| Git::new(git, variables)),
            ..self.copier()
        }
    }

    /// For folders alone.
    fn copier(&self) -> Installer {
        let bundled = self.roots.iter();
        let bundled = bundled.filter(|root| root.source == PluginSource::Bundled);
        let bundled = discover(&bundled.cloned().collect::<Vec<_>>(), &self.only_modules());
        let bundled = bundled.plugins.into_iter();
        Installer {
            root: self.installed.clone(),
            built_in: self.reserved.modules.clone(),
            bundled: bundled
                .map(|plugin| (plugin.manifest.id, plugin.manifest.name))
                .collect(),
            git: None,
        }
    }

    fn only_modules(&self) -> Reserved {
        Reserved {
            modules: self.reserved.modules.clone(),
            is_tool: None,
        }
    }

    /// The approval of an older copy goes first, so that new code never runs under it.
    async fn put_in_place(
        &self,
        prepared: Prepared,
        kind: InstallKind,
    ) -> Result<PluginInstalled, PluginError> {
        let (id, name) = (prepared.id.clone(), prepared.name.clone());
        let _installing = Installing::start(&self.installing, &id);
        let forgotten = self.settings.set_plugin_approval(&id, None);
        forgotten.map_err(|error| {
            PluginError::new(
                PluginReason::Io,
                format!("{name} wasn't installed: {}.", error.reason()),
            )
        })?;
        self.host.stop(&id).await;
        let source = match &prepared.source {
            Source::Folder(folder) => folder.display().to_string(),
            Source::Git(address) => address.clone(),
        };
        let (git_ref, commit) = (prepared.branch.clone(), prepared.commit.clone());
        let folder = prepared.swap_in()?;
        let dir = folder.display().to_string();
        let install = PluginInstall {
            dir: dir.clone(),
            source,
            kind,
            git_ref,
            commit,
            installed_at: iso_now(),
        };
        let recorded = self.settings.set_plugin_install(&id, Some(&install));
        recorded.map_err(|error| {
            let what = format!("{name} was copied, but Uncut couldn't record where it came from");
            cannot(what, error)
        })?;
        drop(_installing);
        let found = self.refresh().await;
        let winner = found.plugins.iter().find(|plugin| plugin.id() == id);
        let winner = winner.map(|plugin| plugin.folder.shown());
        let note = winner.filter(|winner| *winner != dir).map(|winner| {
            format!(
                "Another plugin with the id {id} comes first ({winner}), so the one you installed \
                 isn't used until that one is removed."
            )
        });
        Ok(PluginInstalled {
            id,
            note,
            plugins: self.infos(&found),
        })
    }

    pub async fn uninstall(&self, id: &str) -> Result<Vec<PluginInfo>, PluginError> {
        let _changing = self.changing.lock().await;
        let found = self.refresh().await;
        let plugins = found.plugins.iter();
        let mut same = plugins.filter(|plugin| plugin.id() == id);
        let of_user = same.clone().find(|plugin| !plugin.is_bundled());
        let broken = found.broken.iter();
        let mut broken = broken
            .filter(|broken| broken.id.as_deref() == Some(id))
            .filter(|broken| broken.source == PluginSource::User);
        let folder = of_user
            .map(|plugin| &plugin.folder)
            .or_else(|| broken.next().map(|broken| &broken.folder));
        let Some(folder) = folder else {
            return Err(match same.next() {
                Some(_) => PluginError::new(
                    PluginReason::Bundled,
                    "That plugin ships with Uncut and can't be removed.",
                ),
                None => PluginError::unknown(id),
            });
        };
        if !install::is_removable(&self.installed, folder) {
            return Err(PluginError::new(
                PluginReason::NotRemovable,
                format!(
                    "Uncut didn't install that plugin (it's in {}), so it doesn't remove it: \
                     delete the folder yourself.",
                    folder.shown()
                ),
            ));
        }
        self.host.stop(id).await;
        install::remove(&self.installed, folder)
            .map_err(|error| cannot("Couldn't remove it", error))?;
        self.settings
            .set_plugin_install(id, None)
            .map_err(|error| {
                cannot(
                    "It was removed, but Uncut couldn't update its settings",
                    error,
                )
            })?;
        let found = self.refresh().await;
        Ok(self.infos(&found))
    }

    /// The plugins that come along. One is enabled when the copy in use was made from here.
    pub async fn catalog(&self) -> Catalog {
        let found = self.refresh().await;
        let installs = self.settings.plugin_installs();
        let approvals = self.settings.plugin_approvals();
        let listed = discover(std::slice::from_ref(&self.catalog), &self.only_modules());
        let entries = listed.plugins.iter().map(|plugin| {
            let install = installs.get(plugin.id());
            let install = install.filter(|install| install.kind == InstallKind::Catalog);
            let copy = install.and_then(|install| {
                found.plugins.iter().find(|own| {
                    own.id() == plugin.id()
                        && !own.is_bundled()
                        && own.folder.shown() == install.dir
                })
            });
            let is_ready = copy.map(|copy| is_approved(copy, approvals.get(copy.id())));
            entry(plugin, is_ready)
        });
        let problems = listed.broken.iter().map(|broken| {
            let id = broken.id.clone();
            let id = id.unwrap_or_else(|| broken.folder.shown());
            format!("{id}: {}", broken.problem)
        });
        Catalog {
            plugins: entries.collect(),
            problems: problems.collect(),
        }
    }

    /// Copies a plugin of the catalog into the installed ones. The user allows it afterwards, but
    /// one whose work Uncut does itself brings no program to ask about.
    pub async fn enable(&self, id: &str) -> Result<PluginInstalled, PluginError> {
        let _changing = self.changing.lock().await;
        let listed = discover(std::slice::from_ref(&self.catalog), &self.only_modules());
        let entry = listed.plugins.iter().find(|plugin| plugin.id() == id);
        let entry = entry.ok_or_else(|| {
            PluginError::new(
                PluginReason::UnknownPlugin,
                format!("There's no plugin {id} in Uncut's catalog."),
            )
        })?;
        let installer = self.copier();
        let prepared = match &entry.folder {
            Folder::OnDisk(folder) => {
                let wanted = Wanted {
                    source: folder.display().to_string(),
                    ..Wanted::default()
                };
                installer.prepare(&wanted).await?
            }
            shipped => installer.prepare_shipped(shipped)?,
        };
        let installed = self.put_in_place(prepared, InstallKind::Catalog).await?;
        let (found, plugin) = self.find(id).await?;
        if !self.is_done_here(&plugin) {
            return Ok(installed);
        }
        self.allow(&plugin)?;
        Ok(PluginInstalled {
            plugins: self.infos(&found),
            ..installed
        })
    }

    /// Removes the copy that `enable` made, and no other.
    pub async fn disable(&self, id: &str) -> Result<Vec<PluginInfo>, PluginError> {
        let installs = self.settings.plugin_installs();
        let install = installs.get(id);
        if install.is_none_or(|install| install.kind != InstallKind::Catalog) {
            return Err(PluginError::new(
                PluginReason::NotRemovable,
                format!(
                    "{id} wasn't enabled from Uncut's catalog, so Disable doesn't remove it \
                     (Remove does, in its row)."
                ),
            ));
        }
        self.uninstall(id).await
    }

    /// The plugins that may be used now.
    async fn allowed(&self) -> Vec<Plugin> {
        let found = self.found().await;
        let approvals = self.settings.plugin_approvals();
        let installing = lock(&self.installing).clone();
        let allowed = found.plugins.iter().filter(|plugin| {
            is_approved(plugin, approvals.get(plugin.id())) && !installing.contains(plugin.id())
        });
        allowed.cloned().collect()
    }

    /// The same, those that are part of Uncut first, so that their names are theirs.
    pub async fn allowed_own_first(&self) -> Vec<Plugin> {
        let mut allowed = self.allowed().await;
        allowed.sort_by_key(|plugin| !plugin.is_bundled());
        allowed
    }

    /// What the allowed plugins add. Nothing of one that isn't allowed ever shows.
    pub async fn contributions(&self) -> Contributions {
        let allowed = self.allowed().await;
        Contributions::merge(allowed.iter().map(|plugin| &plugin.contributions))
    }

    pub async fn skills(&self) -> Vec<Skill> {
        let allowed = self.allowed_own_first().await;
        let merged = Contributions::merge(allowed.iter().map(|plugin| &plugin.contributions));
        let mut skills = merged.skills;
        skills.retain(|skill| !self.skills_off.contains(&skill.name));
        skills
    }

    /// The tools for the agent. The words of a plugin that isn't allowed never reach it.
    pub async fn tools(&self) -> Vec<Tool> {
        let allowed = self.allowed().await;
        let tools = allowed.into_iter().flat_map(|plugin| {
            let name = plugin.manifest.name;
            plugin.tools.into_iter().map(move |tool| Tool {
                description: format!("{} (Plugin: {name}.)", tool.description),
                ..tool
            })
        });
        tools.collect()
    }

    /// For `modules_list`: the plugins and whether each may be used.
    pub async fn with_status(&self) -> (Arc<Discovery>, IndexMap<String, PluginApproval>) {
        (self.found().await, self.settings.plugin_approvals())
    }

    /// Calls a tool for the agent. None when no plugin has it.
    pub async fn call_tool(&self, call: Call, project: Option<&Path>) -> Option<Called> {
        let found = self.found().await;
        let mut plugins = found.plugins.iter();
        let plugin = plugins.find(|plugin| plugin.tools.iter().any(|tool| tool.name == call.tool));
        let plugin = Arc::new(plugin?.clone());
        let words: Words = |plugin, approval| refusal(plugin, approval);
        let result = self.call(&plugin, call, project, words).await;
        Some(Called { plugin, result })
    }

    /// Calls any tool of a plugin for Uncut itself, also those that the agent doesn't see.
    pub async fn call_plugin(&self, id: &str, own: OwnCall) -> PluginResult {
        let found = self.refresh().await;
        let plugin = found.plugins.iter().find(|plugin| plugin.id() == id);
        let Some(plugin) = plugin else {
            let reason = broken(&found, id);
            let reason = reason.unwrap_or_else(|| format!("There's no plugin {id}."));
            return PluginResult::error(reason);
        };
        let words: Words = |plugin, approval| {
            (!is_approved(plugin, approval)).then(|| {
                format!(
                    "{} isn't allowed to run yet: allow it in Settings, the Capture step.",
                    plugin.name()
                )
            })
        };
        if !plugin.runs() {
            return PluginResult::error(format!(
                "{} doesn't run a program, so it has no tools to call.",
                plugin.name()
            ));
        }
        let plugin = Arc::new(plugin.clone());
        self.call(&plugin, own.call, own.project.as_deref(), words)
            .await
    }

    /// Lets the allowed plugins with rules of their own look at the project, all at once.
    pub async fn ask_checkers(self: &Arc<Self>, project: &Value, folder: &Path) -> Vec<Called> {
        let mut checkers = self.allowed().await;
        let has_own = |plugin: &Plugin| plugin.contributions.rules.iter().any(Rule::is_of_program);
        checkers.retain(|plugin| plugin.runs() && has_own(plugin));
        let asked = checkers.into_iter().map(|plugin| {
            let (plugins, folder) = (Arc::clone(self), folder.to_path_buf());
            let call = Call {
                tool: "check".into(),
                arguments: json!({ "project": project }),
                timeout: Some(LONGEST_CHECK),
                ..Call::default()
            };
            tokio::spawn(async move {
                let words: Words = |plugin, approval| {
                    let refused = refusal(plugin, approval);
                    refused.map(|_| format!("{} isn't allowed to run.", plugin.name()))
                };
                let plugin = Arc::new(plugin);
                let result = plugins.call(&plugin, call, Some(&folder), words).await;
                Called { plugin, result }
            })
        });
        let mut answers = Vec::new();
        for asked in asked.collect::<Vec<_>>() {
            answers.extend(asked.await.ok());
        }
        answers
    }

    async fn call(
        &self,
        plugin: &Arc<Plugin>,
        mut call: Call,
        project: Option<&Path>,
        words: Words,
    ) -> PluginResult {
        let refused = self.refusal_now(Arc::clone(plugin), words);
        if let Some(refusal) = refused() {
            return PluginResult::error(refusal);
        }
        let mut told = context(plugin, project);
        told.extend(std::mem::take(&mut call.context));
        call.context = told;
        let spec = spec_of(plugin).filter(|_| !self.is_done_here(plugin));
        if let Some(spec) = spec {
            return self.host.call(&spec, call, refused).await;
        }
        let provider = lock(&self.providers).get(plugin.id()).cloned();
        match provider {
            Some(provider) => provider.call(call).await,
            None => PluginResult::error(format!(
                "{} isn't available in this version of Uncut yet.",
                plugin.name()
            )),
        }
    }

    /// Asks the settings each time, so that an approval taken back counts at once.
    fn refusal_now(&self, plugin: Arc<Plugin>, words: Words) -> Allowed {
        let settings = self.settings.clone();
        let installing = lock(&self.installing).contains(plugin.id());
        Arc::new(move || {
            if installing {
                return Some(format!(
                    "The plugin {} is being installed right now. Try again in a moment.",
                    plugin.id()
                ));
            }
            let approvals = settings.plugin_approvals();
            words(&plugin, approvals.get(plugin.id()))
        })
    }

    /// The end of Uncut.
    pub async fn stop(&self) {
        self.host.stop_all().await;
    }
}

type Words = fn(&Plugin, Option<&PluginApproval>) -> Option<String>;

struct Installing<'a> {
    all: &'a Mutex<HashSet<String>>,
    id: String,
}

impl<'a> Installing<'a> {
    fn start(all: &'a Mutex<HashSet<String>>, id: &str) -> Self {
        lock(all).insert(id.to_string());
        Self {
            all,
            id: id.to_string(),
        }
    }
}

impl Drop for Installing<'_> {
    fn drop(&mut self) {
        lock(self.all).remove(&self.id);
    }
}

fn broken(found: &Discovery, id: &str) -> Option<String> {
    let mut broken = found.broken.iter();
    let broken = broken.find(|broken| broken.id.as_deref() == Some(id))?;
    Some(format!("The plugin {id} can't be used: {}", broken.problem))
}

/// None for a plugin without a program of its own.
fn spec_of(plugin: &Plugin) -> Option<Spec> {
    let program = plugin.manifest.program.as_ref()?;
    Some(Spec {
        id: plugin.id().to_string(),
        name: plugin.name().to_string(),
        folder: plugin.folder.path()?.to_path_buf(),
        command: program.command.clone(),
        arguments: program.arguments.clone(),
        timeout: Duration::from_secs_f64(program.timeout),
    })
}

fn entry(plugin: &Plugin, is_ready: Option<bool>) -> CatalogEntry {
    let manifest = &plugin.manifest;
    CatalogEntry {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        description: manifest.description.clone().unwrap_or_default(),
        version: manifest.version.clone(),
        kind: manifest.kind.clone(),
        capabilities: manifest.capabilities.clone(),
        tools: plugin.tools.iter().map(|tool| tool.name.clone()).collect(),
        runs: plugin.runs(),
        contributes: plugin.contributions.names(),
        enabled: is_ready.is_some(),
        author: manifest.author.clone(),
        asks: Some(asks(plugin)),
        status: is_ready.map(status),
        icon: plugin.icon.clone(),
    }
}

fn cannot(what: impl Display, error: impl Display) -> PluginError {
    PluginError::new(PluginReason::Io, format!("{what}: {error}"))
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}
