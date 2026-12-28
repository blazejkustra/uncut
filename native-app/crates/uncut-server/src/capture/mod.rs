//! Recordings on their way into the open project: takes of this Mac, and devices through Argent.

mod argent;
mod declared;
mod kept;
pub(crate) mod names;
mod unfinished;
pub(crate) mod without_window;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use uncut_core::plan::Overrun;
use uncut_media::capture::Recorder;
use uncut_media::tools::Tools;
use uncut_model::Id;
use uncut_plugins::Plugins;
use uncut_protocol::{
    Answer, BootedDevice, CaptureOptions, CaptureStarted, CaptureState, DeviceRecording,
    MultiLayout, NO_ARGENT, RecordFlow, Refusal, SaveMulti, SaveTake, SavedMulti, SavedTake,
    ShotAgain, StartCapture, TakeKind, UnfinishedTake,
};
use uncut_store::iso_now;

use crate::imports::{AddedTake, Adopted, NewTake, TakeFile};
use crate::plugins::Programs;
use crate::refusals::{closing, of_capture};
use crate::service::{Core, OpeningId, ProjectThread};
use argent::{Argent, ArgentTools, Asked, MODULE, Manner, Prepare};

pub(crate) use argent::find_argent;
pub(crate) use declared::{Applied, Declared};
pub(crate) use kept::keep_for_its_users;
pub(crate) use unfinished::forget;
pub use unfinished::note_take;

const NOT_ADDED: &str = "Argent isn't added. It is in Settings, under Plugins.";
const NO_PROJECT: &str = "Open a project first: recordings go into its media folder.";
/// In the source of a take that shows them.
const TOUCHES: &str = "touches";
const MOST_PARTS: usize = 4;
/// As the window names it in the folder of a take.
const MICROPHONE_FILE: &str = "mic.m4a";

pub(crate) struct Captures {
    argent: Arc<Argent>,
    tools: Tools,
    project: ProjectThread,
    /// Records this computer's screen when there is no window that does.
    pub recorder: Option<Arc<dyn Recorder>>,
    /// Read by each recording of that recorder until its files are complete or gone.
    pub recorder_at_work: Arc<RwLock<()>>,
    /// By device.
    recording: Mutex<HashMap<String, Running>>,
    booting: Mutex<HashSet<String>>,
}

struct Running {
    since: String,
    flow: Option<String>,
    opening: OpeningId,
}

impl Captures {
    pub fn new(
        plugins: &Plugins,
        programs: Arc<Programs>,
        tools: Tools,
        project: ProjectThread,
        recorder: Option<Arc<dyn Recorder>>,
    ) -> Arc<Self> {
        let argent = Arc::new(Argent::new(programs));
        plugins.provide(MODULE, Arc::new(ArgentTools(Arc::clone(&argent))));
        Arc::new(Self {
            argent,
            tools,
            project,
            recorder,
            recorder_at_work: Arc::default(),
            recording: Mutex::default(),
            booting: Mutex::default(),
        })
    }

    fn recording(&self) -> MutexGuard<'_, HashMap<String, Running>> {
        self.recording
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn booting(&self) -> MutexGuard<'_, HashSet<String>> {
        self.booting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn opening(&self) -> Result<Option<OpeningId>, Refusal> {
        self.project.ask(|desk| Ok(desk.opening())).await
    }

    async fn state(&self) -> Result<CaptureState, Refusal> {
        let opening = self.opening().await?;
        let of = |(device, running): (&String, &Running)| DeviceRecording {
            device: device.clone(),
            started_at: running.since.clone(),
            flow: running.flow.clone(),
        };
        let recording = self.recording().iter().map(of).collect();
        let folder = opening.as_ref().map(|opening| opening.folder.as_path());
        self.argent.state(folder, recording).await.map_err(failed)
    }

    async fn boot(&self, device: String) -> Result<BootedDevice, Refusal> {
        if !self.booting().insert(device.clone()) {
            return Err(failed("That device is starting already.".to_owned()));
        }
        let booted = self.argent.boot(&device).await;
        self.booting().remove(&device);
        booted.map_err(failed)
    }

    fn begin(
        &self,
        device: &str,
        flow: Option<String>,
        opening: OpeningId,
    ) -> Result<String, Refusal> {
        let mut recording = self.recording();
        if recording.contains_key(device) {
            return Err(failed("That device is being recorded already.".to_owned()));
        }
        let since = iso_now();
        let running = Running {
            since: since.clone(),
            flow,
            opening,
        };
        recording.insert(device.to_owned(), running);
        Ok(since)
    }

    async fn start(&self, asked: StartCapture) -> Result<CaptureStarted, Refusal> {
        let opening = self.opening().await?.ok_or_else(no_project)?;
        let folder = opening.folder.clone();
        let options = asked.options.unwrap_or_default();
        let prepare = Prepare::new(options.orientation, options.bundle_id.as_deref());
        let prepare = prepare.map_err(failed)?;
        let started_at = self.begin(&asked.device, None, opening)?;
        let request = Asked {
            device: &asked.device,
            project: &folder,
            prepare,
            manner: manner_of(&options),
        };
        if let Err(problem) = self.argent.start(&request).await {
            self.recording().remove(&asked.device);
            return Err(failed(problem));
        }
        Ok(CaptureStarted {
            device: asked.device,
            started_at,
        })
    }

    async fn stop(self: Arc<Self>, device: String) -> Result<SavedTake, Refusal> {
        let running = self.recording().remove(&device);
        let running =
            running.ok_or_else(|| failed("That device isn't being recorded.".to_owned()))?;
        let take = self.argent.stop(&device).await.map_err(failed)?;
        self.bring(take.path, argent::source_of(&device, None), running.opening)
            .await
    }

    async fn record(self: Arc<Self>, asked: RecordFlow) -> Result<SavedTake, Refusal> {
        let opening = self.opening().await?.ok_or_else(no_project)?;
        let folder = opening.folder.clone();
        let (length, flow) = argent::flow(&folder, &asked.flow, None).map_err(failed)?;
        let prepare = Prepare::new(asked.orientation, asked.bundle_id.as_deref());
        let prepare = prepare.map_err(failed)?;
        self.begin(&asked.device, Some(asked.flow), opening.clone())?;
        let request = Asked {
            device: &asked.device,
            project: &folder,
            prepare,
            manner: Manner {
                shows_touches: asked.show_touches == Some(true),
                ..Manner::default()
            },
        };
        let recorded = self
            .argent
            .record(request, &length, &CancellationToken::new())
            .await;
        self.recording().remove(&asked.device);
        let take = recorded.map_err(failed)?;
        let mut source = argent::source_of(&asked.device, Some(&flow));
        if asked.show_touches == Some(true) {
            source[TOUCHES] = true.into();
        }
        self.bring(take.path, source, opening).await
    }

    async fn shoot_again(self: Arc<Self>, media: Id) -> Result<ShotAgain, Refusal> {
        let opening = self.opening().await?.ok_or_else(no_project)?;
        let folder = opening.folder.clone();
        let again = argent::Again::of(&folder, &media, None).map_err(failed)?;
        let name = again.name.clone();
        let device = again.device.clone();
        self.begin(&device, Some(again.flow.clone()), opening.clone())?;
        let cancel = CancellationToken::new();
        let recorded = self.argent.record_again(&folder, again, &cancel).await;
        self.recording().remove(&device);
        let (take, source) = recorded.map_err(failed)?;
        let recording = declared::Recording {
            path: take.path,
            source,
            name: None,
        };
        let replacing = Declared::Replace {
            media,
            recording,
            overrun: Overrun::Trim,
        };
        let work = move || self.apply(replacing, opening, None);
        let applied = tokio::task::spawn_blocking(work).await;
        let applied = applied.map_err(|_| closing())?.map_err(failed)?;
        let warnings = take.warning.into_iter().chain(applied.warnings);
        Ok(ShotAgain {
            name,
            warnings: warnings.collect(),
        })
    }

    /// Blocks.
    pub fn apply(
        &self,
        asked: Declared,
        opening: OpeningId,
        turn: Option<String>,
    ) -> Result<Applied, String> {
        asked.apply(&self.tools, &self.project, opening, turn)
    }

    /// A recording of the window that an agent asked for. The microphone's file lies beside it.
    /// Blocks.
    pub fn add_for_turn(
        &self,
        path: PathBuf,
        source: Option<String>,
        opening: OpeningId,
        turn: String,
    ) -> Result<AddedTake, String> {
        let microphone = path.with_file_name(MICROPHONE_FILE);
        let is_there = microphone.is_file();
        let file = |path, kind, device| TakeFile {
            path,
            kind,
            device,
            offset_ms: 0.0,
        };
        let mut files = vec![file(path, TakeKind::Screen, source.clone())];
        if is_there {
            files.push(file(microphone, TakeKind::Voiceover, None));
        }
        let take = NewTake {
            opening,
            files,
            name: source,
            at: None,
            layout: MultiLayout::default(),
            turn: Some(turn),
        };
        take.add(&self.tools, &self.project)
    }

    async fn bring(
        self: Arc<Self>,
        path: PathBuf,
        source: serde_json::Value,
        opening: OpeningId,
    ) -> Result<SavedTake, Refusal> {
        let work = move || {
            let recording = declared::Recording {
                path,
                source,
                name: None,
            };
            let brought = recording.bring(&self.tools, &self.project, opening, None);
            brought.map(|adopted| saved_device(&adopted))
        };
        let brought = tokio::task::spawn_blocking(work).await;
        brought.map_err(|_| closing())?.map_err(failed)
    }
}

pub(crate) fn save(core: &Arc<Core>, asked: SaveTake) -> Answer<SavedTake> {
    let part = TakeFile {
        path: PathBuf::from(asked.path),
        kind: asked.kind,
        device: asked.device,
        offset_ms: 0.0,
    };
    let saving = add(
        core,
        vec![part],
        asked.name,
        asked.place_at,
        MultiLayout::default(),
    );
    Box::pin(async move {
        let saved = saving.await?;
        let item = saved.items.first();
        let media = saved.media.first();
        let media = media.ok_or_else(|| failed("Nothing was added.".to_owned()))?;
        Ok(SavedTake {
            media_id: media.media_id.clone(),
            name: media.name.clone(),
            seconds: saved.seconds,
            item_id: item.map(|item| item.item_id.clone()),
            track_id: item.map(|item| item.track_id.clone()),
        })
    })
}

pub(crate) fn save_multi(core: &Arc<Core>, asked: SaveMulti) -> Answer<SavedMulti> {
    let kinds: HashSet<_> = asked.parts.iter().map(|part| part.kind).collect();
    let problem = if asked.parts.is_empty() || asked.parts.len() > MOST_PARTS {
        Some("A take has one to four sources.")
    } else if kinds.len() != asked.parts.len() {
        Some("Each source can be in a take once.")
    } else {
        None
    };
    if let Some(problem) = problem {
        return Box::pin(std::future::ready(Err(failed(problem.to_owned()))));
    }
    let parts = asked.parts.into_iter().map(|part| TakeFile {
        path: PathBuf::from(part.path),
        kind: part.kind,
        device: part.device,
        offset_ms: part.offset_ms,
    });
    let layout = asked.layout.unwrap_or_default();
    add(core, parts.collect(), asked.name, asked.place_at, layout)
}

fn add(
    core: &Arc<Core>,
    files: Vec<TakeFile>,
    name: Option<String>,
    at: Option<f64>,
    layout: MultiLayout,
) -> Answer<SavedMulti> {
    let captures = Arc::clone(&core.captures);
    let opening = core.project.ask(|desk| Ok(desk.opening()));
    let runtime = core.runtime.clone();
    Box::pin(async move {
        let opening = opening.await?.ok_or_else(no_project)?;
        let take = NewTake {
            opening,
            files,
            name,
            at: at.filter(|at| at.is_finite() && *at >= 0.0).map(f64::floor),
            layout,
            turn: None,
        };
        let adding = runtime.spawn_blocking(move || take.add(&captures.tools, &captures.project));
        let taken = adding.await.map_err(|_| closing())?.map_err(failed)?;
        Ok(taken.saved)
    })
}

pub(crate) fn unfinished(core: &Arc<Core>) -> Answer<Vec<UnfinishedTake>> {
    let captures = Arc::clone(&core.captures);
    core.with_project(no_project, move |open| {
        Ok(unfinished::list(
            &captures.tools,
            &open.folder,
            &open.project,
        ))
    })
}

/// Adds a take as it would have been added.
pub(crate) fn recover(core: &Arc<Core>, id: String) -> Answer<SavedMulti> {
    let opening = core.project.ask(|desk| Ok(desk.opening()));
    let core = Arc::clone(core);
    Box::pin(async move {
        let opening = opening.await?.ok_or_else(no_project)?;
        let take = unfinished::saving(&opening.folder, &id).map_err(failed)?;
        save_multi(&core, take).await
    })
}

pub(crate) fn shoot_again(core: &Arc<Core>, media: Id) -> Answer<ShotAgain> {
    ask(core, async move |captures| {
        captures.shoot_again(media).await
    })
}

pub(crate) fn devices(core: &Arc<Core>) -> Answer<CaptureState> {
    ask(core, async |captures| captures.state().await)
}

pub(crate) fn boot(core: &Arc<Core>, device: String) -> Answer<BootedDevice> {
    ask(core, async move |captures| captures.boot(device).await)
}

pub(crate) fn start(core: &Arc<Core>, asked: StartCapture) -> Answer<CaptureStarted> {
    ask(core, async move |captures| captures.start(asked).await)
}

pub(crate) fn stop(core: &Arc<Core>, device: String) -> Answer<SavedTake> {
    work(core, async move |captures| captures.stop(device).await)
}

pub(crate) fn record(core: &Arc<Core>, asked: RecordFlow) -> Answer<SavedTake> {
    ask(core, async move |captures| captures.record(asked).await)
}

/// Only with the plugin, or while something that it started goes on.
fn ask<T, F>(core: &Arc<Core>, job: impl FnOnce(Arc<Captures>) -> F + Send + 'static) -> Answer<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T, Refusal>> + Send + 'static,
{
    let plugins = Arc::clone(&core.plugins);
    work(core, async move |captures| {
        let records = !captures.recording().is_empty();
        if !records && !is_added(&plugins).await {
            return Err(of_capture(NO_ARGENT, NOT_ADDED));
        }
        job(captures).await
    })
}

pub(crate) async fn is_added(plugins: &Plugins) -> bool {
    plugins.is_allowed(MODULE).await
}

/// Goes on when nobody waits for the answer any more, so that no recording is left behind.
fn work<T, F>(core: &Arc<Core>, work: impl FnOnce(Arc<Captures>) -> F) -> Answer<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T, Refusal>> + Send + 'static,
{
    let working = core.runtime.spawn(work(Arc::clone(&core.captures)));
    Box::pin(async move { working.await.map_err(|_| closing())? })
}

fn manner_of(options: &CaptureOptions) -> Manner {
    Manner {
        shows_touches: options.show_touches == Some(true),
        skips_still_parts: options.trim_static == Some(true),
        most_seconds: options.max_seconds,
        name: None,
    }
}

fn saved_device(adopted: &Adopted) -> SavedTake {
    let (frames, fps) = adopted.length();
    SavedTake {
        media_id: adopted.media.id.clone(),
        name: adopted.media.name.clone(),
        seconds: (frames / fps * 100.0).round() / 100.0,
        item_id: None,
        track_id: None,
    }
}

fn is_in_captures(project: &Path, file: &Path) -> bool {
    let folder = project.join(uncut_protocol::CAPTURE_FOLDER).canonicalize();
    let file = file.canonicalize();
    matches!((folder, file), (Ok(folder), Ok(file)) if file.starts_with(&folder) && file.is_file())
}

fn failed(problem: String) -> Refusal {
    of_capture("failed", problem)
}

fn no_project() -> Refusal {
    of_capture("no-project", NO_PROJECT)
}
