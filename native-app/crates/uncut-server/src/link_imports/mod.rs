//! Imports from a link, through a plugin that runs the user's own yt-dlp. Uncut neither has a
//! yt-dlp nor downloads one, and agents can't start an import.

mod files;
mod names;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uncut_compat::number;
use uncut_compat::text::{first_units, trim};
use uncut_model::Media;
use uncut_plugins::{Call, OwnCall, PluginResult, Plugins, Step};
use uncut_protocol::{
    Answer, DropPlace, LINK_PLUGIN, LinkJob, LinkKind, LinkPhase, LinkRequest, LinkStarted,
    LinkTool, PluginStatus, Refusal,
};
use uncut_store::iso_now;
use uuid::Uuid;

use crate::imports::Brought;
use crate::plugins::Programs;
use crate::refusals;
use crate::service::{Core, Hub, OpeningId, Order};
use files::Landing;
use names::{checked_link, file_stem, media_name};

const FINISHED_KEPT: usize = 10;
const NO_PROJECT: &str = "Open a project first: what's imported goes into its Media.";
const NO_TOOL: &str = "yt-dlp isn't installed. Install it with: brew install yt-dlp";
const NOT_ADDED: &str = "It was downloaded but couldn't be added";
/// Homebrew's, for a Mac app whose PATH doesn't have them.
const USUAL_FOLDERS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];
const LONGEST_LOOK: Duration = Duration::from_secs(20);
const LONGEST_DOWNLOAD: Duration = Duration::from_secs(6 * 60 * 60);
const LONGEST_TITLE: usize = 500;
const LONGEST_VERSION: usize = 32;

type Jobs = Arc<Hub<Vec<LinkJob>>>;

pub(crate) struct LinkImports {
    plugins: Arc<Plugins>,
    programs: Arc<Programs>,
    jobs: Jobs,
    running: Mutex<HashMap<String, Running>>,
}

struct Running {
    cancel: CancellationToken,
    landing: Option<Landing>,
}

/// A download that may start.
struct Wanted {
    job: String,
    link: String,
    request: LinkRequest,
    opening: OpeningId,
    cancel: CancellationToken,
}

struct Downloaded {
    file: PathBuf,
    title: Option<String>,
}

impl LinkImports {
    pub fn new(plugins: Arc<Plugins>, programs: Arc<Programs>, order: &Arc<Order>) -> Arc<Self> {
        Arc::new(Self {
            plugins,
            programs,
            jobs: Hub::new(order, Vec::new()),
            running: Mutex::default(),
        })
    }

    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    pub fn cancel(&self, job: &str) {
        if let Some(running) = self.running().get(job) {
            running.cancel.cancel();
        }
    }

    /// Ends the downloads. Their files go in `clear`, once the plugin can't write any more.
    pub fn stop(&self) {
        for running in self.running().values() {
            running.cancel.cancel();
        }
    }

    pub fn clear(&self) {
        for running in self.running().values() {
            if let Some(landing) = &running.landing {
                landing.clear();
            }
        }
    }

    fn running(&self) -> MutexGuard<'_, HashMap<String, Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// None when the plugin may run.
    async fn plugin_problem(&self) -> Option<&'static str> {
        let plugins = self.plugins.list().await;
        let plugin = plugins.iter().find(|plugin| plugin.id == LINK_PLUGIN);
        Some(match plugin.map(|plugin| plugin.status) {
            Some(PluginStatus::Ready) => return None,
            Some(PluginStatus::NeedsApproval) => {
                "Import from link isn't allowed yet: allow it in Settings › Plugins."
            }
            Some(PluginStatus::Broken) => {
                "The Import from link plugin can't be used right now: look at it in Settings › \
                 Plugins."
            }
            None => "Import from link is a plugin: install it from Settings › Plugins first.",
        })
    }

    async fn ask(&self, call: Call) -> PluginResult {
        let own = OwnCall {
            call,
            project: None,
        };
        self.plugins.call_plugin(LINK_PLUGIN, own).await
    }

    /// Where the plugin looks for yt-dlp and ffmpeg.
    async fn search_path(&self) -> String {
        let environment = self.programs.environment().await;
        let is_bare = environment.own().text("UNCUT_SHELL_ENV") == Some("off");
        let usual = USUAL_FOLDERS.iter().filter(|_| !is_bare).copied();
        let path = environment.path();
        let path = path.to_string_lossy();
        let folders = path.split(':').map(trim).chain(usual);
        let mut seen = HashSet::new();
        let folders = folders.filter(|folder| folder.starts_with('/') && seen.insert(*folder));
        folders.collect::<Vec<_>>().join(":")
    }

    async fn look_for_tool(&self) -> LinkTool {
        if let Some(problem) = self.plugin_problem().await {
            return LinkTool {
                problem: Some(problem.into()),
                ..LinkTool::default()
            };
        }
        let call = Call {
            tool: "check".into(),
            arguments: json!({ "searchPath": self.search_path().await }),
            timeout: Some(LONGEST_LOOK),
            ..Call::default()
        };
        let looked = self.ask(call).await;
        if looked.is_error {
            let said = Some(looked.said()).filter(|said| !said.is_empty());
            let problem = "Import from link couldn't look for yt-dlp.";
            return LinkTool {
                problem: said.or(Some(problem.into())),
                ..LinkTool::default()
            };
        }
        let tool = looked.structured.unwrap_or_default();
        if tool["found"] != true {
            return LinkTool::default();
        }
        let version = tool["version"].as_str();
        LinkTool {
            found: true,
            path: tool["path"].as_str().map(str::to_owned),
            version: version.map(|version| first_units(version, LONGEST_VERSION)),
            problem: None,
        }
    }

    fn update(&self, id: &str, change: impl FnOnce(&mut LinkJob)) {
        self.jobs.update(|jobs| {
            if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                change(job);
            }
        });
    }

    async fn run(self: &Arc<Self>, core: &Core, wanted: &Wanted) {
        let done = self.import(core, wanted).await;
        self.update(&wanted.job, |job| {
            job.status = None;
            match done {
                Ok(media) => {
                    job.phase = LinkPhase::Done;
                    job.media_id = Some(media.id);
                    job.name = Some(media.name);
                }
                Err(_) if wanted.cancel.is_cancelled() => job.phase = LinkPhase::Cancelled,
                Err(problem) => {
                    job.phase = LinkPhase::Failed;
                    job.error = Some(problem);
                }
            }
        });
    }

    async fn import(self: &Arc<Self>, core: &Core, wanted: &Wanted) -> Result<Media, String> {
        let short: String = wanted.job.chars().take(8).collect();
        let (project, stem) = (wanted.opening.folder.clone(), format!("link-{short}"));
        let landing = on_disk(move || Landing::in_project(&project, stem)).await??;
        if let Some(running) = self.running().get_mut(&wanted.job) {
            running.landing = Some(landing.clone());
        }
        let downloaded = self.download(wanted, &landing).await;
        let Downloaded { file, title } = match downloaded {
            Ok(downloaded) => downloaded,
            Err(problem) => {
                on_disk(move || landing.clear()).await?;
                return Err(problem);
            }
        };
        let stem = file_stem(title.as_deref());
        let file = on_disk(move || landing.name(file, &stem)).await?;
        if wanted.cancel.is_cancelled() {
            remove(file).await;
            return Err(String::new());
        }
        self.update(&wanted.job, |job| {
            job.phase = LinkPhase::Importing;
            job.status = Some("Adding it to Media…".into());
            job.progress = Some(1.0);
        });
        self.add(core, wanted, file, title).await
    }

    async fn download(
        self: &Arc<Self>,
        wanted: &Wanted,
        landing: &Landing,
    ) -> Result<Downloaded, String> {
        let request = &wanted.request;
        let (imports, job) = (Arc::clone(self), wanted.job.clone());
        let call = Call {
            tool: "download".into(),
            arguments: json!({
                "url": wanted.link,
                "kind": request.kind,
                "quality": request.quality.unwrap_or_default(),
                "folder": landing.folder,
                "stem": landing.stem,
                "searchPath": self.search_path().await,
            }),
            timeout: Some(LONGEST_DOWNLOAD),
            cancel: wanted.cancel.clone(),
            progress: Some(Arc::new(move |step| {
                imports.update(&job, |job| show(job, step));
            })),
            ..Call::default()
        };
        let made = self.ask(call).await;
        if wanted.cancel.is_cancelled() {
            return Err(String::new());
        }
        if made.is_error {
            let turned_off = self.plugin_problem().await.map(str::to_owned);
            let said = Some(made.said()).filter(|said| !said.is_empty());
            let problem = turned_off.or(said);
            return Err(problem.unwrap_or_else(|| "yt-dlp stopped before it finished.".to_owned()));
        }
        let made = made.structured.unwrap_or_default();
        let title = made["title"].as_str().map(trim);
        let title = title.filter(|title| !title.is_empty());
        let title = title.map(|title| first_units(title, LONGEST_TITLE));
        if title.is_some() {
            self.update(&wanted.job, |job| job.title.clone_from(&title));
        }
        let (landing, named) = (landing.clone(), made["file"].as_str().map(str::to_owned));
        let file = on_disk(move || landing.finished(named.as_deref())).await?;
        let file = file.ok_or("yt-dlp finished but no file came out.")?;
        Ok(Downloaded { file, title })
    }

    async fn add(
        &self,
        core: &Core,
        wanted: &Wanted,
        file: PathBuf,
        title: Option<String>,
    ) -> Result<Media, String> {
        let open = core.shown.project();
        let open = open.filter(|open| open.folder == wanted.opening.folder);
        let media = open.iter().flat_map(|open| &open.project.media);
        let taken = media.map(|media| media.name.clone()).collect();
        let is_video = wanted.request.kind == LinkKind::Video;
        let quality = is_video.then(|| json!(wanted.request.quality.unwrap_or_default()));
        let brought = Brought::new(
            media_name(title.as_deref(), &taken),
            "import.link",
            [
                ("url", Some(json!(wanted.link))),
                ("title", title.map(Value::from)),
                ("kind", Some(json!(wanted.request.kind))),
                ("quality", quality),
                ("tool", Some("yt-dlp".into())),
            ],
        );
        let place = wanted.request.drop.as_ref().map(|place| DropPlace {
            frame: number::round(place.frame).max(0.0),
            track: place.track.clone().filter(|track| !track.is_empty()),
            leaves_overlays: place.leaves_overlays,
        });
        let opening = wanted.opening.clone();
        let taken = core.imports.bring(opening, file.clone(), brought, place);
        let taken = taken.await;
        let taken = taken.map_err(|problem| format!("{NOT_ADDED}: {problem}"))?;
        let Some(media) = taken.media else {
            remove(file).await;
            let problem = taken.problem.unwrap_or_else(|| "nothing was added".into());
            return Err(format!("{NOT_ADDED}: {problem}"));
        };
        Ok(media)
    }
}

async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let working = tokio::task::spawn_blocking(work);
    working
        .await
        .map_err(|_| "The import stopped after an error of its own.".to_owned())
}

async fn remove(file: PathBuf) {
    let _ = tokio::fs::remove_file(file).await;
}

fn show(job: &mut LinkJob, step: Step) {
    let total = step.total.filter(|total| *total != 0.0);
    let done = step.done / total.unwrap_or(1.0);
    let done = if done.is_nan() {
        0.0
    } else {
        done.clamp(0.0, 1.0)
    };
    let message = step.message.filter(|message| !message.is_empty());
    let percent = || format!("Downloading… {}%", number::round(done * 100.0));
    job.progress = Some(done);
    job.status = Some(message.unwrap_or_else(percent));
}

pub(crate) fn check(core: &Arc<Core>) -> Answer<LinkTool> {
    let links = Arc::clone(&core.links);
    let looking = core
        .runtime
        .spawn(async move { links.look_for_tool().await });
    Box::pin(async move { looking.await.map_err(|_| refusals::closing()) })
}

/// Answers with the job as soon as it runs.
pub(crate) fn start(core: &Arc<Core>, request: LinkRequest) -> Answer<LinkStarted> {
    let opening = core.project.ask(|desk| Ok(desk.opening()));
    let starting = core
        .runtime
        .spawn(begin(Arc::clone(core), request, opening));
    Box::pin(async move { starting.await.map_err(|_| refusals::closing())? })
}

async fn begin(
    core: Arc<Core>,
    request: LinkRequest,
    opening: Answer<Option<OpeningId>>,
) -> Result<LinkStarted, Refusal> {
    let links = Arc::clone(&core.links);
    let opening = opening
        .await?
        .ok_or_else(|| refusals::of_link("no-project", NO_PROJECT))?;
    if let Some(problem) = links.plugin_problem().await {
        return Err(refusals::of_link("no-plugin", problem));
    }
    let link = checked_link(&request.url);
    let link = link.map_err(|problem| refusals::of_link("bad-url", problem))?;
    let tool = links.look_for_tool().await;
    if let Some(problem) = tool.problem {
        return Err(refusals::of_link("failed", problem));
    }
    if !tool.found {
        return Err(refusals::of_link("no-tool", NO_TOOL));
    }
    let id = Uuid::new_v4().to_string();
    let job = waiting(&id, &link, &request, &opening);
    let cancel = CancellationToken::new();
    let running = Running {
        cancel: cancel.clone(),
        landing: None,
    };
    links.running().insert(id.clone(), running);
    links.jobs.update(|jobs| add(jobs, job));
    let wanted = Wanted {
        job: id.clone(),
        link,
        request,
        opening,
        cancel,
    };
    tokio::spawn(async move {
        links.run(&core, &wanted).await;
        links.running().remove(&wanted.job);
    });
    Ok(LinkStarted { job_id: id })
}

fn waiting(id: &str, link: &str, request: &LinkRequest, opening: &OpeningId) -> LinkJob {
    LinkJob {
        id: id.to_owned(),
        project_dir: opening.folder.display().to_string(),
        url: link.to_owned(),
        kind: request.kind,
        quality: request.quality.unwrap_or_default(),
        phase: LinkPhase::Running,
        progress: None,
        status: Some("Starting yt-dlp…".into()),
        title: None,
        error: None,
        media_id: None,
        name: None,
        started_at: iso_now(),
    }
}

/// Puts the finished jobs behind those that still run, and forgets the oldest of them.
fn add(jobs: &mut Vec<LinkJob>, job: LinkJob) {
    let runs = |job: &LinkJob| matches!(job.phase, LinkPhase::Running | LinkPhase::Importing);
    let (mut kept, finished): (Vec<_>, Vec<_>) = jobs.drain(..).partition(runs);
    let forgotten = finished.len().saturating_sub(FINISHED_KEPT);
    kept.extend(finished.into_iter().skip(forgotten));
    kept.push(job);
    *jobs = kept;
}
