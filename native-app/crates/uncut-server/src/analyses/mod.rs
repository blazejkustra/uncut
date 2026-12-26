//! What there is to know of the open project's media, made when somebody asks for it, and the
//! speech models that transcripts need.

mod wire;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{env, thread};

use rustix::fs::{Access, access};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use uncut_analysis::models::{ModelInfo, Models, Source, model_named};
use uncut_analysis::transcript::{WHISPER_PROGRAM, sweep_forgotten_folders};
use uncut_analysis::{
    Analyzer, JobPhase, Outcome, Queue, Requested, Surroundings, Target, TargetKind, cached_result,
};
use uncut_media::tools::Tools;
use uncut_model::{Media, MediaKind};
use uncut_protocol::{
    AnalysisJob, AnalysisProgress, AnalysisResult, AnalysisStarted, Analyze, Answer, AnyModel,
    CachedAnalysis, ExportJob, Refusal, TranscriptionState, WhichModel,
};
use uncut_store::Settings;

use crate::exports::is_busy;
use crate::service::{Core, Hub, Order, Shown, ShownProject};

pub(crate) struct Analyses {
    pub queue: Queue,
    pub models: Models,
    pub jobs: Arc<Hub<Vec<AnalysisJob>>>,
    pub speech: Arc<Hub<TranscriptionState>>,
    settings: Settings,
    /// Held while a model is chosen, so that the saved one and the shown one are the same.
    choosing: Mutex<()>,
    holds: Mutex<Holds>,
}

/// Why the analyses that run stand still.
#[derive(Clone, Copy, Debug, Default)]
struct Holds {
    by_export: bool,
    by_playback: bool,
}

/// What the analyses are started with.
pub(crate) struct Start<'a> {
    pub data_folder: &'a Path,
    pub tools: Tools,
    /// Where `whisper-cli` is looked for.
    pub tools_path: OsString,
    /// Where the speech models come from, when it isn't their usual place.
    pub model_address: Option<String>,
    pub exports: Arc<Hub<Vec<ExportJob>>>,
    pub shown: Arc<Shown>,
    pub order: &'a Arc<Order>,
}

impl Analyses {
    pub fn start(start: Start) -> Arc<Self> {
        thread::spawn(|| sweep_forgotten_folders(&env::temp_dir()));
        let settings = Settings::in_folder(start.data_folder);
        let folder = start.data_folder.join("models");
        let source = start.model_address.map_or(Source::Usual, Source::Mirror);
        let speech = Hub::new(start.order, wire::no_models(&folder));
        let told = Arc::clone(&speech);
        let chosen = settings.whisper_model();
        let models = Models::new(folder, chosen.as_deref(), source, move |state| {
            told.set(wire::speech_state(&state));
        });
        speech.set(wire::speech_state(&models.state()));
        let jobs = Hub::new(start.order, Vec::new());
        let told = Arc::clone(&jobs);
        let (exports, shown, tools_path) = (start.exports, start.shown, start.tools_path);
        let queue = Queue::new(Surroundings {
            tools: start.tools,
            models: models.clone(),
            find_whisper: Box::new(move || find_program(&tools_path, WHISPER_PROGRAM)),
            on_change: Box::new(move |jobs| told.set(jobs.iter().map(wire::job).collect())),
            is_export_busy: Box::new(move || is_busy(&exports.now())),
            is_open: Box::new(move |folder| shown.folder().as_deref() == Some(folder)),
        });
        Arc::new(Self {
            queue,
            models,
            jobs,
            speech,
            settings,
            choosing: Mutex::default(),
            holds: Mutex::default(),
        })
    }

    /// Lets exports go first, and stops what belongs to a project that isn't open any more.
    pub fn follow(
        self: &Arc<Self>,
        shown: &Shown,
        exports: &Arc<Hub<Vec<ExportJob>>>,
        on: &Handle,
    ) {
        let wake = Arc::<Notify>::default();
        let projects = shown.snapshots.listen(Arc::clone(&wake));
        let exports_change = exports.listen(Arc::clone(&wake));
        let (analyses, exports) = (Arc::downgrade(self), Arc::clone(exports));
        let mut open: Option<PathBuf> = None;
        let mut was_busy = false;
        on.spawn(async move {
            loop {
                wake.notified().await;
                let Some(analyses) = analyses.upgrade() else {
                    return;
                };
                if let Some(now) = projects.newest() {
                    let now = now.map(|snapshot| PathBuf::from(snapshot.dir));
                    if now != open {
                        analyses.queue.keep_only(now.as_deref());
                        open = now;
                    }
                }
                exports_change.newest();
                let is_busy = is_busy(&exports.now());
                if is_busy != was_busy {
                    was_busy = is_busy;
                    analyses.hold(|holds| holds.by_export = is_busy);
                    analyses.queue.exports_changed();
                }
            }
        });
    }

    /// Makes what runs stand still while playback needs the computer.
    pub fn hold_for_playback(&self, is_held: bool) {
        self.hold(|holds| holds.by_playback = is_held);
    }

    fn hold(&self, change: impl FnOnce(&mut Holds)) {
        let mut holds = lock(&self.holds);
        change(&mut holds);
        self.queue.hold(holds.by_export || holds.by_playback);
    }

    pub fn stop(&self) {
        self.queue.close();
        self.models.close();
    }

    fn select(&self, model: &'static ModelInfo) -> Result<(), Refusal> {
        let _choosing = lock(&self.choosing);
        if model.id == self.models.selected().id {
            return Ok(());
        }
        let saved = self.settings.set_whisper_model(model.id);
        saved.map_err(|error| speech_refusal("failed", error.to_string()))?;
        self.models.select(model);
        Ok(())
    }
}

/// Asks for results of a media. Those that aren't there yet become jobs.
pub(crate) fn start(core: &Arc<Core>, asked: Analyze) -> Answer<Vec<AnalysisStarted>> {
    let analyses = Arc::clone(&core.analyses);
    with_open_project(core, move |open| {
        let media = media_of(&open, &asked.media_id)?;
        let names = asked.analyzers.as_ref();
        let names = names.map(|names| names.iter().map(String::as_str));
        let analyzers = Analyzer::asked(names);
        let analyzers = analyzers.map_err(|why| refusal("unknown-analyzer", why))?;
        let target = target_of(&open, media);
        let requests = analyzers.into_iter().map(|analyzer| {
            let requested = analyses.queue.request(&target, analyzer, None);
            (analyzer, requested)
        });
        let requests: Vec<_> = requests.collect();
        let started = requests.into_iter().map(|(analyzer, requested)| {
            let started = started(analyzer, requested);
            started
                .map_err(|why| refusal("failed", format!("Couldn't analyse {}: {why}", media.id)))
        });
        started.collect()
    })
}

fn started(analyzer: Analyzer, requested: Requested) -> Result<AnalysisStarted, String> {
    let (state, job_id) = match &requested.job {
        Some(job) if job.phase == JobPhase::Running => {
            (AnalysisProgress::Running, Some(job.id.clone()))
        }
        Some(job) => (AnalysisProgress::Queued, Some(job.id.clone())),
        None => match requested.outcome_now().unwrap_or(Outcome::Cancelled) {
            Outcome::Done { .. } => (AnalysisProgress::Done, None),
            Outcome::Failed(why) => return Err(why),
            Outcome::Cancelled => {
                return Err("The project closed before the analysis could start.".to_owned());
            }
        },
    };
    Ok(AnalysisStarted {
        analyzer: wire::name_of(analyzer),
        state,
        job_id,
    })
}

/// A result that is there already. Nothing is analysed.
pub(crate) fn cached(core: &Arc<Core>, asked: CachedAnalysis) -> Answer<AnalysisResult> {
    with_open_project(core, move |open| {
        let media = media_of(&open, &asked.media_id)?;
        let file = open.folder.join(&media.path);
        let result = cached_result(&open.folder, &file, wire::analyzer_of(asked.analyzer));
        let without = asked.omit.unwrap_or_default();
        let result = result.map(|mut result| {
            if let Value::Object(fields) = &mut result {
                fields.retain(|name, _| !without.contains(name));
            }
            result
        });
        Ok(AnalysisResult { result })
    })
}

/// Downloads a model, or the chosen one. The answer doesn't wait for it.
pub(crate) fn download(core: &Arc<Core>, which: AnyModel) -> Answer<()> {
    let analyses = Arc::clone(&core.analyses);
    core.off_the_loop(move || {
        let model = match &which.model {
            Some(id) => known_model(id)?,
            None => analyses.models.selected(),
        };
        analyses.models.download(model);
        Ok(())
    })
}

pub(crate) fn select_model(core: &Arc<Core>, which: WhichModel) -> Answer<()> {
    let analyses = Arc::clone(&core.analyses);
    core.off_the_loop(move || analyses.select(known_model(&which.model)?))
}

fn known_model(id: &str) -> Result<&'static ModelInfo, Refusal> {
    let unknown = || {
        speech_refusal(
            "unknown-model",
            format!("There's no speech model \"{id}\"."),
        )
    };
    model_named(id).ok_or_else(unknown)
}

fn with_open_project<T: Send + 'static>(
    core: &Arc<Core>,
    work: impl FnOnce(ShownProject) -> Result<T, Refusal> + Send + 'static,
) -> Answer<T> {
    let no_project = || refusal("no-project", "Open a project first.");
    core.with_project(no_project, work)
}

fn media_of<'a>(open: &'a ShownProject, id: &str) -> Result<&'a Media, Refusal> {
    let media = open.project.media.iter().find(|media| media.id == id);
    let unknown = || {
        refusal(
            "unknown-media",
            format!("There's no media \"{id}\" in this project."),
        )
    };
    media.map(AsRef::as_ref).ok_or_else(unknown)
}

fn target_of(open: &ShownProject, media: &Media) -> Target {
    let probe = media.probe.as_ref();
    let frames = probe.and_then(|probe| probe.frames);
    Target {
        project: open.folder.clone(),
        media: media.id.clone(),
        path: open.folder.join(&media.path),
        kind: match media.kind {
            MediaKind::Video => TargetKind::Video,
            MediaKind::Audio => TargetKind::Audio,
            MediaKind::Image => TargetKind::Image,
        },
        has_sound: probe.and_then(|probe| probe.has_audio),
        seconds: frames.map(|frames| frames / open.project.canvas.fps),
    }
}

fn find_program(path: &OsString, name: &str) -> Option<PathBuf> {
    let programs = env::split_paths(path).map(|folder| folder.join(name));
    let mut programs = programs.filter(|program| program.is_file());
    programs.find(|program| access(program, Access::EXEC_OK).is_ok())
}

fn refusal(reason: &str, message: impl Into<String>) -> Refusal {
    Refusal {
        details: json!({ "_tag": "AnalysisError" }),
        ..Refusal::new(reason, message)
    }
}

fn speech_refusal(reason: &str, message: impl Into<String>) -> Refusal {
    Refusal {
        details: json!({ "_tag": "TranscriptionError" }),
        ..Refusal::new(reason, message)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
