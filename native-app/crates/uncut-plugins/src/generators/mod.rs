//! Making pictures, videos and sounds: with the user's keys, with plugins, or drawn by Claude.

pub mod drawn;
mod error;
mod grants;
mod keys;
mod names;
mod of_plugins;
mod plan;
pub mod services;
pub mod spend;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uncut_compat::trouble;
use uncut_protocol::{
    GenerateKind, GeneratorChoice, GeneratorInfo, GeneratorOption, GeneratorOptionKind,
    KeyProvider, WhichChoices,
};
use uncut_store::{Secret, folder_in_project};

pub use drawn::{Draws, Film};
pub use error::{GenerateError, GenerateReason};
pub use grants::{FETCH, GRANT, Grant, Grants, OpenGrant};
pub use keys::{Keys, provider_name};
pub use names::{display_name, file_name};
pub use of_plugins::{PluginGenerator, generators_of, read_choices};
pub use plan::{Plan, Planned};
pub use services::{Addresses, NewFile, OwnGenerator, Sent, Status};

use crate::host::{Call, PluginResult, Progress};
use crate::service::{OwnCall, Plugins};
use drawn::Wanted;
use services::{ElevenLabs, Generated, Input, Job, Service, Web};

/// Below the project.
pub const FOLDER: &str = "media/generated";
/// The bundled plugin whose work Uncut does itself.
const ELEVENLABS: &str = "uncut.elevenlabs";
/// The choices of the voices, by the option's name.
const VOICE: &str = "voice";
/// Music may take minutes.
const LONGEST_CALL: Duration = Duration::from_secs(15 * 60);
const LONGEST_CHOICES: Duration = Duration::from_secs(20);

const NOBODY_DRAWS: &str = "Drawing needs Claude Code, which isn't set up here.";
const NO_SCRIPT: &str = "content must be a scene script for kind video: one JavaScript file with a default export (docs_read graphics). An SVG makes a still, kind image.";

pub struct Generators {
    plugins: Arc<Plugins>,
    keys: Keys,
    addresses: Addresses,
    web: Arc<Web>,
    grants: Grants,
    draws: Option<Arc<dyn Draws>>,
    /// Names of files that are being made. A file is there only at the end.
    reserved: Mutex<HashSet<PathBuf>>,
    reported: Mutex<HashSet<String>>,
}

/// Where a result goes, and who hears of it.
pub struct Target {
    /// The project's folder.
    pub project: PathBuf,
    pub canvas: (u32, u32),
    pub cancel: CancellationToken,
    pub status: Status,
    /// Called right before the first request that may cost something.
    pub sent: Sent,
}

/// A file in the project that isn't its media yet. It is removed again unless it is kept.
pub struct Made {
    pub file: NewFile,
    pub model: String,
    /// In dollars.
    pub cost: f64,
}

struct Reservation<'a> {
    all: &'a Mutex<HashSet<PathBuf>>,
    out: PathBuf,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        lock(self.all).remove(&self.out);
    }
}

impl Generators {
    /// Answers the requests of the plugins' programs from now on.
    pub fn new(
        plugins: Arc<Plugins>,
        keys: Keys,
        addresses: Addresses,
        draws: Option<Arc<dyn Draws>>,
    ) -> Self {
        let web = Arc::new(Web::new(addresses.reach));
        let grants = Grants::new(Arc::clone(&web));
        plugins.host().serve(grants.requests());
        Self {
            plugins,
            keys,
            addresses,
            web,
            grants,
            draws,
            reserved: Mutex::default(),
            reported: Mutex::default(),
        }
    }

    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    /// Those of the allowed plugins.
    pub async fn of_plugins(&self) -> Vec<PluginGenerator> {
        let mut plugins = self.plugins.allowed_own_first().await;
        plugins.retain(|plugin| plugin.manifest.kind == "generator");
        let mut own: Vec<_> = OwnGenerator::ALL.iter().map(|one| one.about().id).collect();
        own.push(drawn::ID);
        let (generators, skipped) = generators_of(&plugins, &own);
        for line in skipped {
            if lock(&self.reported).insert(line.clone()) {
                tracing::warn!("{line}");
            }
        }
        generators
    }

    pub async fn list(&self) -> Vec<GeneratorInfo> {
        let mut infos = vec![self.drawn_info()];
        for generator in OwnGenerator::ALL {
            let has_key = self.keys.has(generator.about().provider).await;
            infos.push(own_info(generator, has_key));
        }
        for generator in self.of_plugins().await {
            let needs = self.needs(&generator).await;
            infos.push(plugin_info(generator, needs));
        }
        infos
    }

    fn drawn_info(&self) -> GeneratorInfo {
        let sizes = drawn::SIZES.map(String::from);
        GeneratorInfo {
            kinds: vec![GenerateKind::Image, GenerateKind::Video],
            sizes: sizes.into(),
            seconds: Some(drawn::LENGTHS.into()),
            ready: true,
            ..info(
                drawn::ID,
                "SVG",
                GenerateKind::Image,
                "Uses your Claude Code, no key needed",
            )
        }
    }

    async fn needs(&self, generator: &PluginGenerator) -> Option<String> {
        match generator.provider {
            Some(provider) if self.keys.has(provider).await => None,
            Some(provider) => Some(needs_key(provider)),
            None if self.works_here(generator).await => None,
            None => Some(not_yet(generator)),
        }
    }

    async fn works_here(&self, generator: &PluginGenerator) -> bool {
        let plugins = self.plugins.allowed_own_first().await;
        let mut plugins = plugins.iter();
        let plugin = plugins.find(|plugin| plugin.id() == generator.plugin.id);
        plugin.is_some_and(|plugin| self.plugins.has_worker(plugin))
    }

    /// The key right before its request.
    async fn key(&self, provider: KeyProvider) -> Result<Secret, GenerateError> {
        self.keys.get(provider).await?.ok_or_else(|| {
            GenerateError::new(
                GenerateReason::NeedsKey,
                format!("{}. Add it in Settings › Keys.", needs_key(provider)),
            )
        })
    }

    fn service(&self, provider: KeyProvider) -> Result<Service, GenerateError> {
        let service = self.addresses.service(provider);
        service.ok_or_else(|| {
            let name = provider_name(provider);
            GenerateError::failed(format!("{name} makes nothing."))
        })
    }

    /// Makes a file in the project's folder.
    pub async fn make(&self, plan: &Plan, target: &Target) -> Result<Made, GenerateError> {
        let cancelled = || GenerateError::failed("Cancelled.");
        tokio::select! {
            biased;
            () = target.cancel.cancelled() => Err(cancelled()),
            made = self.make_now(plan, target) => made,
        }
    }

    async fn make_now(&self, plan: &Plan, target: &Target) -> Result<Made, GenerateError> {
        if let Some(generator) = OwnGenerator::with_id(&plan.generator) {
            let provider = generator.about().provider;
            let (key, service) = (self.key(provider).await?, self.service(provider)?);
            let place = self.reserve(plan, &target.project).await?;
            let made = generator
                .generate(&plan.input(), &self.job(target, &service, &key, &place.out))
                .await
                .map_err(GenerateError::failed)?;
            return Ok(made.into());
        }
        if plan.generator == drawn::ID {
            let place = self.reserve(plan, &target.project).await?;
            let made = match plan.kind {
                GenerateKind::Video => self.animate(plan, target, &place.out).await,
                _ => self.draw(plan, target, &place.out).await,
            };
            return made.map_err(GenerateError::failed);
        }
        let generators = self.of_plugins().await;
        let generator = generators.iter().find(|one| one.id == plan.generator);
        let generator = generator.ok_or_else(|| {
            GenerateError::new(
                GenerateReason::UnknownGenerator,
                format!(
                    "{} isn't available any more (its plugin was turned off or removed).",
                    plan.generator
                ),
            )
        })?;
        let Some(provider) = generator.provider else {
            let place = self.reserve(plan, &target.project).await?;
            return self.make_locally(generator, plan, target, &place.out).await;
        };
        let (key, service) = (self.key(provider).await?, self.service(provider)?);
        let place = self.reserve(plan, &target.project).await?;
        let made = if self.is_done_by_uncut(generator).await {
            self.make_with_elevenlabs(generator, plan, target, (&service, &key), &place.out)
                .await
        } else {
            self.make_with_program(generator, plan, target, (service, key), &place.out)
                .await
        };
        let (file, model) = made.map_err(GenerateError::failed)?;
        Ok(Made {
            file,
            model,
            cost: plan.estimate,
        })
    }

    fn job<'a>(
        &'a self,
        target: &'a Target,
        service: &'a Service,
        key: &'a Secret,
        out: &'a Path,
    ) -> Job<'a> {
        Job {
            web: &self.web,
            service,
            key,
            out,
            status: &target.status,
            sent: &target.sent,
            look_again: self.addresses.look_again,
        }
    }

    /// The ElevenLabs plugin that is part of Uncut has no program.
    async fn is_done_by_uncut(&self, generator: &PluginGenerator) -> bool {
        generator.plugin.id == ELEVENLABS && {
            let plugins = self.plugins.allowed_own_first().await;
            let mut plugins = plugins.iter();
            let plugin = plugins.find(|plugin| plugin.id() == ELEVENLABS);
            plugin.is_some_and(|plugin| plugin.folder.path().is_none())
        }
    }

    async fn make_with_elevenlabs(
        &self,
        generator: &PluginGenerator,
        plan: &Plan,
        target: &Target,
        (service, key): (&Service, &Secret),
        out: &Path,
    ) -> Result<(NewFile, String), String> {
        let elevenlabs = ElevenLabs {
            web: &self.web,
            service,
            key,
        };
        let job = self.job(target, service, key, out);
        elevenlabs
            .generate(
                &generator.local_id,
                &plan.prompt,
                plan.seconds,
                &plan.options,
                &job,
            )
            .await
    }

    /// The program asks through Uncut. Only the file that Uncut saved for it counts.
    async fn make_with_program(
        &self,
        generator: &PluginGenerator,
        plan: &Plan,
        target: &Target,
        (service, key): (Service, Secret),
        out: &Path,
    ) -> Result<(NewFile, String), String> {
        let name = &generator.plugin.name;
        (target.status)(&format!("Asking {name}…"));
        let grant = self.grants.open(Grant {
            plugin: generator.plugin.id.clone(),
            service,
            key,
            cancel: target.cancel.clone(),
            out: Some(out.to_path_buf()),
            sent: Arc::clone(&target.sent),
        });
        let mut arguments = json!({
            "generator": generator.local_id,
            "prompt": plan.prompt,
            "options": plan.options,
        });
        if let Some(seconds) = plan.seconds {
            arguments["seconds"] = uncut_compat::json::number(seconds);
        }
        let call = Call {
            tool: generator.tool.clone(),
            arguments,
            context: [(GRANT.to_string(), Value::from(grant.token.clone()))]
                .into_iter()
                .collect(),
            timeout: Some(LONGEST_CALL),
            cancel: target.cancel.clone(),
            progress: Some(progress_of(target)),
        };
        let result = self.call(&generator.plugin.id, call).await;
        let saved = grant.end();
        if result.is_error {
            return Err(said_or(&result, || {
                format!("{name} stopped before it finished.")
            }));
        }
        let file = saved.ok_or_else(|| format!("{name} finished without making a file."))?;
        Ok((file, model_in(&result, generator)))
    }

    async fn call(&self, plugin: &str, call: Call) -> PluginResult {
        let own = OwnCall {
            call,
            project: None,
        };
        self.plugins.call_plugin(plugin, own).await
    }

    /// A generator without a key runs on this computer and writes the file Uncut names.
    async fn make_locally(
        &self,
        generator: &PluginGenerator,
        plan: &Plan,
        target: &Target,
        out: &Path,
    ) -> Result<Made, GenerateError> {
        if !self.works_here(generator).await {
            return Err(GenerateError::failed(format!("{}.", not_yet(generator))));
        }
        let name = &generator.plugin.name;
        let file = NewFile::at(services::with_extension(out, "wav"));
        (target.status)(&format!("Asking {name}…"));
        let call = Call {
            tool: generator.tool.clone(),
            arguments: json!({
                "generator": generator.local_id,
                "prompt": plan.prompt,
                "options": plan.options,
                "out": file.path(),
            }),
            timeout: Some(LONGEST_CALL),
            cancel: target.cancel.clone(),
            progress: Some(progress_of(target)),
            ..Call::default()
        };
        let result = self.call(&generator.plugin.id, call).await;
        if result.is_error {
            let stopped = || format!("{name} stopped before it finished.");
            return Err(GenerateError::failed(said_or(&result, stopped)));
        }
        let is_file = |about: std::fs::Metadata| about.is_file() && about.len() > 0;
        if !std::fs::symlink_metadata(file.path()).is_ok_and(is_file) {
            let nothing = format!("{name} finished without making a file.");
            return Err(GenerateError::failed(nothing));
        }
        Ok(Made {
            file,
            model: model_in(&result, generator),
            cost: 0.0,
        })
    }

    async fn draw(&self, plan: &Plan, target: &Target, out: &Path) -> Result<Made, String> {
        let size = pixels_of(plan, target)?;
        let (markup, model) = match &plan.content {
            Some(content) => (content.clone(), "written by the agent"),
            None => {
                (target.status)("Drawing it…");
                let draws = self.draws.as_ref().ok_or(NOBODY_DRAWS)?;
                let wanted = Wanted {
                    prompt: plan.prompt.clone(),
                    size,
                };
                let answer = draws
                    .draw(
                        drawn::question(&wanted),
                        drawn::RULES,
                        target.cancel.clone(),
                    )
                    .await?;
                let drawing = drawn::drawing_in(&answer).ok_or(
                    "Claude's answer had no SVG in it. Try again, or say more about what to draw.",
                )?;
                (drawing, "claude")
            }
        };
        Ok(Made {
            file: drawn::write(&markup, size, out).await?,
            model: model.into(),
            cost: 0.0,
        })
    }

    async fn animate(&self, plan: &Plan, target: &Target, out: &Path) -> Result<Made, String> {
        let script = match &plan.content {
            Some(content) => Some(drawn::script_in(content).ok_or(NO_SCRIPT)?),
            None => None,
        };
        let model = match script {
            Some(_) => "written by the agent",
            None => "claude",
        };
        let file = NewFile::at(services::with_extension(out, "mp4"));
        let film = Film {
            prompt: plan.prompt.clone(),
            script,
            size: drawn::film_size(pixels_of(plan, target)?),
            seconds: plan.seconds.unwrap_or(drawn::USUAL_LENGTH),
            out: file.path().to_path_buf(),
        };
        let draws = self.draws.as_ref().ok_or(NOBODY_DRAWS)?;
        draws.animate(film, Arc::clone(&target.status)).await?;
        Ok(Made {
            file,
            model: model.into(),
            cost: 0.0,
        })
    }

    /// Takes a free name in the project's folder for generated files. Two jobs with one name in
    /// the same second get two files.
    async fn reserve(&self, plan: &Plan, project: &Path) -> Result<Reservation<'_>, GenerateError> {
        let project = project.to_path_buf();
        let folder = tokio::task::spawn_blocking(move || folder_in(&project)).await;
        let folder = folder.map_err(|_| GenerateError::failed("The project's folder is gone."))?;
        let (folder, taken) = folder.map_err(GenerateError::failed)?;
        let now = jiff::ZonedDateTime::now().datetime();
        let stem = file_name(plan.name.as_deref(), &plan.prompt, now);
        let mut reserved = lock(&self.reserved);
        let numbered = (2..).map(|number| format!("{stem} {number}"));
        let mut names = std::iter::once(stem.clone()).chain(numbered);
        let is_free = |name: &String| {
            !taken.contains(&name.to_lowercase()) && !reserved.contains(&folder.join(name))
        };
        let name = names.find(is_free);
        let out = folder.join(name.unwrap_or(stem));
        if out.parent() != Some(&folder) {
            return Err(GenerateError::failed("That name can't be used for a file."));
        }
        reserved.insert(out.clone());
        Ok(Reservation {
            all: &self.reserved,
            out,
        })
    }

    pub async fn choices(
        &self,
        which: &WhichChoices,
    ) -> Result<Vec<GeneratorChoice>, GenerateError> {
        let generators = self.of_plugins().await;
        let generator = generators.iter().find(|one| one.id == which.generator);
        let generator = generator.ok_or_else(|| {
            GenerateError::new(
                GenerateReason::UnknownGenerator,
                format!("There's no plugin generator {}.", which.generator),
            )
        })?;
        let option = generator.option(&which.option);
        let option = option.filter(|option| option.kind == GeneratorOptionKind::Choice);
        let option = option.ok_or_else(|| {
            GenerateError::bad(format!(
                "{} has no choice {}.",
                generator.name, which.option
            ))
        })?;
        let fixed = option.choices.clone().unwrap_or_default();
        if let Some(choices) = self.local_choices(generator, option).await {
            return Ok(choices);
        }
        let Some(provider) = generator.provider.filter(|_| option.dynamic == Some(true)) else {
            return Ok(fixed);
        };
        let (key, service) = (self.key(provider).await?, self.service(provider)?);
        let choices = async {
            if self.is_done_by_uncut(generator).await && option.id == VOICE {
                let elevenlabs = ElevenLabs {
                    web: &self.web,
                    service: &service,
                    key: &key,
                };
                return elevenlabs.voices().await;
            }
            let label = option.label.to_lowercase();
            self.ask_choices(generator, &option.id, &label, (service, key))
                .await
        };
        let name = &generator.plugin.name;
        let choices = tokio::time::timeout(LONGEST_CHOICES, choices).await;
        let choices = choices.unwrap_or_else(|_| Err(format!("{name} didn't answer in time.")));
        choices.map_err(GenerateError::failed)
    }

    async fn local_choices(
        &self,
        generator: &PluginGenerator,
        option: &GeneratorOption,
    ) -> Option<Vec<GeneratorChoice>> {
        let is_local = generator.provider.is_none() && option.dynamic == Some(true);
        let (plugins, id) = (Arc::clone(&self.plugins), generator.plugin.id.clone());
        let option = option.id.clone();
        let asking = is_local.then_some(move || plugins.provided_choices(&id, &option))?;
        tokio::task::spawn_blocking(asking).await.ok()?
    }

    /// With a grant that can only read.
    async fn ask_choices(
        &self,
        generator: &PluginGenerator,
        option: &str,
        label: &str,
        (service, key): (Service, Secret),
    ) -> Result<Vec<GeneratorChoice>, String> {
        let name = &generator.plugin.name;
        let grant = self.grants.open(Grant {
            plugin: generator.plugin.id.clone(),
            service,
            key,
            cancel: CancellationToken::new(),
            out: None,
            sent: Arc::new(|| {}),
        });
        let call = Call {
            tool: "choices".into(),
            arguments: json!({ "generator": generator.local_id, "option": option }),
            context: [(GRANT.to_string(), Value::from(grant.token.clone()))]
                .into_iter()
                .collect(),
            timeout: Some(LONGEST_CHOICES),
            ..Call::default()
        };
        let result = self.call(&generator.plugin.id, call).await;
        if result.is_error {
            let nothing = || format!("{name} couldn't list the {label} choices.");
            return Err(said_or(&result, nothing));
        }
        let choices = read_choices(result.structured.as_ref());
        choices.ok_or_else(|| format!("{name} answered without a list of choices."))
    }
}

impl From<Generated> for Made {
    fn from(made: Generated) -> Self {
        Self {
            file: made.file,
            model: made.model,
            cost: made.cost,
        }
    }
}

fn pixels_of(plan: &Plan, target: &Target) -> Result<(u32, u32), &'static str> {
    drawn::pixels(plan.size.as_deref(), target.canvas).ok_or("That size can't be drawn.")
}

pub fn needs_key(provider: KeyProvider) -> String {
    format!("Needs your {} key", provider_name(provider))
}

fn not_yet(generator: &PluginGenerator) -> String {
    format!(
        "{} isn't available in this version of Uncut yet",
        generator.plugin.name
    )
}

/// The folder for generated files, and the names in it in lower case, without extensions.
fn folder_in(project: &Path) -> Result<(PathBuf, HashSet<String>), String> {
    let folder = folder_in_project(project, FOLDER).map_err(|error| trouble::sentence(&error))?;
    let entries = std::fs::read_dir(&folder).map_err(|error| trouble::sentence(&error))?;
    let names = entries.filter_map(|entry| {
        let name = entry.ok()?.file_name().to_string_lossy().to_lowercase();
        let end = name.rfind('.').unwrap_or(name.len());
        Some(name[..end].to_string())
    });
    let names = names.collect();
    Ok((folder, names))
}

fn info(id: &str, name: &str, kind: GenerateKind, billing: &str) -> GeneratorInfo {
    GeneratorInfo {
        id: id.into(),
        name: name.into(),
        kinds: vec![kind],
        provider: None,
        model: None,
        ready: false,
        needs: None,
        sizes: Vec::new(),
        seconds: None,
        billing: billing.into(),
        plugin: None,
        options: None,
        price: None,
        prompt_label: None,
        placeholder: None,
        max_prompt: None,
        local: None,
    }
}

fn own_info(generator: OwnGenerator, has_key: bool) -> GeneratorInfo {
    let about = generator.about();
    GeneratorInfo {
        provider: Some(about.provider),
        model: Some(about.model.into()),
        ready: has_key,
        needs: (!has_key).then(|| needs_key(about.provider)),
        sizes: about.sizes.iter().map(|size| (*size).into()).collect(),
        seconds: (!about.seconds.is_empty()).then(|| about.seconds.to_vec()),
        ..info(about.id, about.name, about.kind, about.billing)
    }
}

fn plugin_info(generator: PluginGenerator, needs: Option<String>) -> GeneratorInfo {
    GeneratorInfo {
        provider: generator.provider,
        local: generator.provider.is_none().then_some(true),
        model: generator.model,
        ready: needs.is_none(),
        needs,
        seconds: generator.seconds,
        plugin: Some(generator.plugin),
        options: Some(generator.options),
        price: Some(generator.price),
        prompt_label: generator.prompt_label,
        placeholder: generator.placeholder,
        max_prompt: Some(generator.longest_prompt),
        ..info(
            &generator.id,
            &generator.name,
            generator.media,
            &generator.billing,
        )
    }
}

fn progress_of(target: &Target) -> Progress {
    let status = Arc::clone(&target.status);
    Arc::new(move |step| {
        if let Some(message) = step.message {
            status(&message);
        }
    })
}

fn said_or(result: &PluginResult, or: impl FnOnce() -> String) -> String {
    let said = result.said();
    if said.is_empty() { or() } else { said }
}

/// The model the plugin names, when it is a name.
fn model_in(result: &PluginResult, generator: &PluginGenerator) -> String {
    let named = result.structured.as_ref();
    let named = named.and_then(|answer| answer.get("model")?.as_str());
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte);
    let named = named.filter(|name| (1..=80).contains(&name.len()) && name.bytes().all(is_part));
    let own = generator.model.as_deref();
    named.or(own).unwrap_or(&generator.local_id).into()
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Plan {
    fn input(&self) -> Input {
        Input {
            kind: self.kind,
            prompt: self.prompt.clone(),
            size: self.size.clone(),
            seconds: self.seconds,
        }
    }
}
