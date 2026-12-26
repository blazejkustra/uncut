//! The models in the folder they share, and their downloads: one of a model at a time.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tokio::sync::watch;
use uncut_media::Cancel;

use super::catalogue::{ModelInfo, USUAL_ADDRESS, model_named, models, usual_model};
use super::download::{Download, DownloadError, Ending, Expected, PATIENCE, download};
use crate::job::AnalysisError;

/// How often a download tells how far it is.
const REPORT_EVERY: Duration = Duration::from_millis(200);
const WAIT_STEP: Duration = Duration::from_millis(50);

/// Where the models come from.
#[derive(Clone, Debug, Default)]
pub enum Source {
    /// Their usual place. Size and hash have to be the ones we know.
    #[default]
    Usual,
    /// Another server with the same file names, which says how big they are.
    Mirror(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Downloading,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelDownload {
    pub model: &'static str,
    pub phase: Phase,
    pub received: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelState {
    pub info: &'static ModelInfo,
    pub is_installed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelsState {
    /// The one that transcripts use.
    pub selected: &'static str,
    pub folder: PathBuf,
    pub models: Vec<ModelState>,
    pub downloads: Vec<ModelDownload>,
}

type OnChange = Box<dyn Fn(ModelsState) + Send + Sync>;

/// The models on this computer. Clones are the same ones.
#[derive(Clone)]
pub struct Models {
    shared: Arc<Shared>,
}

struct Shared {
    folder: PathBuf,
    source: Source,
    patience: Duration,
    on_change: OnChange,
    state: Mutex<State>,
    /// Woken when a download ends.
    ended: Condvar,
}

struct State {
    selected: &'static ModelInfo,
    installed: Vec<&'static str>,
    downloads: Vec<ModelDownload>,
    running: HashMap<&'static str, Current>,
    /// Held by the thread of a model's download until it has cleaned up. The next one waits for it.
    turns: HashMap<&'static str, Arc<Mutex<()>>>,
    is_closed: bool,
}

struct Running {
    ending: watch::Sender<Option<Ending>>,
    outcome: OnceLock<Result<PathBuf, DownloadError>>,
}

/// The download of a model, and who wants it.
struct Current {
    running: Arc<Running>,
    /// Someone asked for the model itself, so it goes on to the end.
    is_asked: bool,
    /// How many transcripts wait for it. Without any it pauses.
    waiting: usize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Models {
    /// `on_change` hears of every change.
    pub fn new(
        folder: PathBuf,
        selected: Option<&str>,
        source: Source,
        on_change: impl Fn(ModelsState) + Send + Sync + 'static,
    ) -> Self {
        let models = Self {
            shared: Arc::new(Shared {
                folder,
                source,
                patience: PATIENCE,
                on_change: Box::new(on_change),
                state: Mutex::new(State {
                    selected: selected.and_then(model_named).unwrap_or(usual_model()),
                    installed: Vec::new(),
                    downloads: Vec::new(),
                    running: HashMap::new(),
                    turns: HashMap::new(),
                    is_closed: false,
                }),
                ended: Condvar::new(),
            }),
        };
        models.shared.look(&mut models.shared.lock());
        models
    }

    /// Looks again which files are there: one may have been removed by hand.
    pub fn refresh(&self) -> ModelsState {
        let mut state = self.shared.lock();
        if self.shared.look(&mut state) {
            self.shared.tell(&state);
        }
        self.shared.state_of(&state)
    }

    pub fn state(&self) -> ModelsState {
        self.shared.state_of(&self.shared.lock())
    }

    pub fn selected(&self) -> &'static ModelInfo {
        self.shared.lock().selected
    }

    pub fn select(&self, model: &'static ModelInfo) {
        let mut state = self.shared.lock();
        if state.selected.id != model.id {
            state.selected = model;
            self.shared.tell(&state);
        }
    }

    /// Downloads a model, unless it's there or on its way. It goes on until it's done or cancelled.
    pub fn download(&self, model: &'static ModelInfo) {
        let mut state = self.shared.lock();
        if self.shared.look(&mut state) {
            self.shared.tell(&state);
        }
        let is_there = state.installed.contains(&model.id);
        let is_running = state.running.contains_key(model.id);
        if state.is_closed || (is_there && !is_running) {
            return;
        }
        self.current(&mut state, model).is_asked = true;
    }

    /// Stops the download of a model, or all of them, and removes what has come.
    pub fn cancel(&self, model: Option<&str>) {
        let mut state = self.shared.lock();
        let ids: Vec<_> = state.running.keys().copied().collect();
        for id in ids {
            if model.is_none_or(|model| model == id) {
                state.stop(id, Ending::Cancel);
            }
        }
    }

    /// Where a model is. It's downloaded first when it isn't there, and stops when nobody waits for
    /// it any more: what has come stays for the next time.
    pub fn ensure(
        &self,
        model: &'static ModelInfo,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<PathBuf, AnalysisError> {
        let mut state = self.shared.lock();
        if self.shared.look(&mut state) {
            self.shared.tell(&state);
        }
        if state.installed.contains(&model.id) && !state.running.contains_key(model.id) {
            return Ok(self.shared.path(model));
        }
        if state.is_closed || cancel.is_cancelled() {
            return Err(AnalysisError::Cancelled);
        }
        let current = self.current(&mut state, model);
        current.waiting += 1;
        let running = Arc::clone(&current.running);
        let mut told = Instant::now();
        while running.outcome.get().is_none() && !cancel.is_cancelled() {
            let waited = self.shared.ended.wait_timeout(state, WAIT_STEP);
            (state, _) = waited.unwrap_or_else(PoisonError::into_inner);
            if told.elapsed() >= REPORT_EVERY {
                told = Instant::now();
                if let Some(done) = state.share_done(model.id) {
                    drop(state);
                    on_progress(done);
                    state = self.shared.lock();
                }
            }
        }
        state.leave(model.id, &running);
        drop(state);
        match running.outcome.get() {
            Some(Ok(path)) => Ok(path.clone()),
            Some(Err(error)) => Err(couldnt_download(model, error)),
            None => Err(AnalysisError::Cancelled),
        }
    }

    /// Pauses every download, for the end of the program. Nothing starts after it.
    pub fn close(&self) {
        let mut state = self.shared.lock();
        state.is_closed = true;
        let ids: Vec<_> = state.running.keys().copied().collect();
        ids.into_iter().for_each(|id| state.stop(id, Ending::Pause));
    }

    /// The download of a model, begun when there is none.
    fn current<'a>(&self, state: &'a mut State, model: &'static ModelInfo) -> &'a mut Current {
        if !state.running.contains_key(model.id) {
            self.begin(state, model);
        }
        let current = state.running.get_mut(model.id);
        current.expect("a download that has just begun is running")
    }

    fn begin(&self, state: &mut State, model: &'static ModelInfo) {
        let running = Arc::new(Running {
            ending: watch::channel(None).0,
            outcome: OnceLock::new(),
        });
        let current = Current {
            running: Arc::clone(&running),
            is_asked: false,
            waiting: 0,
        };
        state.running.insert(model.id, current);
        let turn = Arc::clone(state.turns.entry(model.id).or_default());
        state.set_download(ModelDownload {
            model: model.id,
            phase: Phase::Downloading,
            received: 0,
            total: Some(model.bytes),
            error: None,
        });
        self.shared.tell(state);
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            let _turn = lock(&turn);
            let outcome = shared.fetch(model, &running);
            shared.end(model, &running, outcome);
        });
    }
}

fn couldnt_download(model: &ModelInfo, error: &DownloadError) -> AnalysisError {
    let name = model.name;
    let megabytes = (model.bytes as f64 / 1e6).round();
    AnalysisError::Failed(match error {
        DownloadError::Stopped => format!(
            "The speech model's download ({name}) was stopped before it finished. Ask again to download it."
        ),
        DownloadError::Failed(why) => {
            format!("The speech model ({name}, {megabytes} MB) couldn't be downloaded: {why}")
        }
    })
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn path(&self, model: &ModelInfo) -> PathBuf {
        self.folder.join(model.file)
    }

    /// Whether other files are there than before.
    fn look(&self, state: &mut State) -> bool {
        let is_there = |path: &Path| fs::metadata(path).is_ok_and(|file| file.len() > 0);
        let there = models().iter().filter(|model| is_there(&self.path(model)));
        let installed: Vec<_> = there.map(|model| model.id).collect();
        let is_new = installed != state.installed;
        state.installed = installed;
        is_new
    }

    fn state_of(&self, state: &State) -> ModelsState {
        let models = models().iter().map(|info| ModelState {
            info,
            is_installed: state.installed.contains(&info.id),
        });
        ModelsState {
            selected: state.selected.id,
            folder: self.folder.clone(),
            models: models.collect(),
            downloads: state.downloads.clone(),
        }
    }

    /// Called under the lock, so changes are heard in their order.
    fn tell(&self, state: &State) {
        (self.on_change)(self.state_of(state));
    }

    fn fetch(
        &self,
        model: &'static ModelInfo,
        running: &Arc<Running>,
    ) -> Result<(), DownloadError> {
        let (address, expected) = match &self.source {
            Source::Usual => (
                USUAL_ADDRESS,
                Some(Expected {
                    bytes: model.bytes,
                    sha256: model.sha256,
                }),
            ),
            Source::Mirror(address) => (address.trim_end_matches('/'), None),
        };
        let order = Download {
            url: format!("{address}/{}", model.file),
            file: self.path(model),
            expected,
            patience: self.patience,
        };
        let mut told: Option<Instant> = None;
        download(
            &order,
            running.ending.subscribe(),
            &mut |received, total| {
                let is_soon = told.is_some_and(|told| told.elapsed() < REPORT_EVERY);
                if is_soon && Some(received) != total {
                    return;
                }
                told = Some(Instant::now());
                let mut state = self.lock();
                if state.is_current(model.id, running) {
                    state.set_download(ModelDownload {
                        model: model.id,
                        phase: Phase::Downloading,
                        received,
                        total,
                        error: None,
                    });
                    self.tell(&state);
                }
            },
        )
    }

    fn end(
        &self,
        model: &'static ModelInfo,
        running: &Arc<Running>,
        outcome: Result<(), DownloadError>,
    ) {
        let mut state = self.lock();
        let is_current = state.is_current(model.id, running);
        if is_current {
            state.running.remove(model.id);
        }
        self.look(&mut state);
        let is_replaced = state.running.contains_key(model.id);
        if outcome.is_ok() || !is_replaced {
            let last = state.downloads.iter().find(|last| last.model == model.id);
            let (last_received, total) = last.map_or((0, None), |last| (last.received, last.total));
            let size = fs::metadata(self.path(model)).map_or(0, |file| file.len());
            let (phase, received, total, error) = match &outcome {
                Ok(()) => (Phase::Done, size, Some(size), None),
                Err(DownloadError::Stopped) => (Phase::Cancelled, 0, total, None),
                Err(DownloadError::Failed(why)) => {
                    (Phase::Failed, last_received, total, Some(why.clone()))
                }
            };
            state.set_download(ModelDownload {
                model: model.id,
                phase,
                received,
                total,
                error,
            });
        }
        let _ = running.outcome.set(outcome.map(|()| self.path(model)));
        self.tell(&state);
        self.ended.notify_all();
    }
}

impl State {
    fn is_current(&self, id: &str, running: &Arc<Running>) -> bool {
        let current = self.running.get(id);
        current.is_some_and(|current| Arc::ptr_eq(&current.running, running))
    }

    fn set_download(&mut self, download: ModelDownload) {
        self.downloads.retain(|other| other.model != download.model);
        self.downloads.push(download);
    }

    fn share_done(&self, id: &str) -> Option<f64> {
        let download = self
            .downloads
            .iter()
            .find(|download| download.model == id)?;
        let total = download.total.filter(|total| *total > 0)?;
        Some((download.received as f64 / total as f64).min(1.0))
    }

    /// It's no longer the model's download: who asks next starts another one.
    fn stop(&mut self, id: &str, ending: Ending) {
        if let Some(current) = self.running.remove(id) {
            current.running.ending.send_replace(Some(ending));
        }
    }

    /// A transcript doesn't wait for the model any more.
    fn leave(&mut self, id: &str, running: &Arc<Running>) {
        let current = self.running.get_mut(id);
        let Some(current) = current.filter(|current| Arc::ptr_eq(&current.running, running)) else {
            return;
        };
        current.waiting -= 1;
        if current.waiting == 0 && !current.is_asked {
            self.stop(id, Ending::Pause);
        }
    }
}
