//! Keeps the index up to date. A scan is cheap and needs nobody's consent: it writes down which
//! clips the recent projects hold and takes in the transcripts they have. Transcribing the rest of
//! the open project is a run, one clip after the other through the analysis queue, that somebody
//! starts. From then on what is new in that project joins, until they cancel.

mod run;
mod scan;

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use self::run::Run;
use self::scan::SeenClip;
use super::project::ProjectFootage;
use super::store::{Counts, Moment, Note, Place, Store, StoreResult};
use crate::analyzer::Analyzer;
use crate::cache::Fingerprint;
use crate::queue::{AnalysisJob, JobPhase, Outcome, Requested, Stage, Target};

/// Several wishes for a scan within this time make one.
pub const SCAN_DELAY: Duration = Duration::from_millis(500);

/// What the indexer needs from its surroundings.
pub struct Surroundings {
    /// The folders and names of the projects that were open lately.
    pub recent_projects: Box<dyn Fn() -> Vec<(PathBuf, String)> + Send + Sync>,
    /// Asks for a transcript.
    pub request: Box<dyn Fn(&Target) -> Asked + Send + Sync>,
    pub cancel_job: Box<dyn Fn(&str) + Send + Sync>,
    /// Hears of every change.
    pub on_status: Box<dyn Fn(Status) + Send + Sync>,
    /// Files in this folder that are named `<fingerprint>-…` go when their clip does.
    pub pictures: PathBuf,
    pub scan_delay: Duration,
}

/// A transcript that was asked for.
pub struct Asked {
    /// The job that makes it. None when it's there already.
    pub job: Option<String>,
    /// The outcome once there is one. After every change of the jobs it's looked at again.
    pub outcome: Box<dyn Fn() -> Option<Outcome> + Send + Sync>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitsFor {
    Export,
    /// The download of the speech model.
    Model,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub is_running: bool,
    pub counts: Counts,
    pub failed: usize,
    pub progress: f64,
    /// The name of the clip that is transcribed.
    pub current: Option<String>,
    pub waits_for: Option<WaitsFor>,
    pub error: Option<String>,
    /// Another number whenever a search may find something else.
    pub revision: u64,
}

/// A moment in a file that is there now.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub moment: Moment,
    pub place: Place,
    /// Whether the open project has the clip.
    pub is_here: bool,
}

pub struct Indexer {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    surroundings: Surroundings,
    store: Mutex<Store>,
    state: Mutex<State>,
    wake: Sender<Message>,
}

#[derive(Default)]
struct State {
    open: Option<Arc<ProjectFootage>>,
    /// The clips of the open project that have a sound.
    clips: Vec<SeenClip>,
    failed: HashSet<String>,
    last_failure: Option<String>,
    /// Media with a transcript that was made for somebody else, by project.
    changed: HashSet<(PathBuf, String)>,
    seen_jobs: HashSet<String>,
    run: Option<Run>,
    revision: u64,
    is_closed: bool,
}

enum Message {
    /// A scan soon.
    Scan,
    /// The run may be able to go on.
    Advance,
    /// Does at once what is due, and says so.
    Settle(Sender<()>),
    Close,
}

impl From<Requested> for Asked {
    fn from(requested: Requested) -> Self {
        let job = requested.job.as_ref().map(|job| job.id.clone());
        Self {
            job,
            outcome: Box::new(move || requested.outcome_now()),
        }
    }
}

impl Indexer {
    /// Looks at the recent projects soon.
    pub fn start(store: Store, surroundings: Surroundings) -> io::Result<Self> {
        let (wake, messages) = channel();
        let shared = Arc::new(Shared {
            surroundings,
            store: Mutex::new(store),
            state: Mutex::default(),
            wake,
        });
        let working = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("uncut-footage".to_owned())
            .spawn(move || working.work(&messages))?;
        shared.scan_soon();
        Ok(Self {
            shared,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub fn status(&self) -> Status {
        self.shared.status()
    }

    /// The open project as it is now. Only other media, or another project, mean a scan.
    pub fn project_changed(&self, open: Option<ProjectFootage>) {
        let mut state = self.shared.state();
        if state.open.as_deref() == open.as_ref() {
            return;
        }
        state.open = open.map(Arc::new);
        drop(state);
        self.shared.scan_soon();
    }

    /// Follows the job of the run, and takes in the transcripts that others asked for.
    pub fn jobs_changed(&self, jobs: &[AnalysisJob]) {
        let mut state = self.shared.state();
        let is_mine = state
            .run
            .as_mut()
            .is_some_and(|run| jobs.iter().any(|job| run.follow(job)));
        let transcripts = jobs
            .iter()
            .filter(|job| job.analyzer == Analyzer::Transcript && job.phase == JobPhase::Done);
        let mut is_new = false;
        for job in transcripts {
            if state.seen_jobs.insert(job.id.clone()) {
                let media = job.media_ids.iter().cloned();
                let media = media.map(|media| (job.project.clone(), media));
                state.changed.extend(media);
                is_new = true;
            }
        }
        drop(state);
        if is_mine {
            self.shared.publish();
            self.shared.send(Message::Advance);
        }
        if is_new {
            self.shared.scan_soon();
        }
    }

    /// Transcribes what is left of the open project, and what is added to it from now on.
    pub fn begin(&self) -> StoreResult<()> {
        let Some(folder) = self.shared.open_folder() else {
            return Ok(());
        };
        self.shared.store().set_auto(&folder, true)?;
        let mut state = self.shared.state();
        state.failed.clear();
        state.last_failure = None;
        drop(state);
        self.shared.scan_soon();
        Ok(())
    }

    /// Stops the run. What is indexed stays.
    pub fn cancel(&self) -> StoreResult<()> {
        let mut state = self.shared.state();
        let job = state.run.as_mut().and_then(Run::stop);
        drop(state);
        if let Some(job) = job {
            (self.shared.surroundings.cancel_job)(&job);
        }
        match self.shared.open_folder() {
            Some(folder) => self.shared.store().set_auto(&folder, false),
            None => Ok(()),
        }
    }

    /// The best moments whose file is there now.
    pub fn search(&self, text: &str, is_only_here: bool, limit: usize) -> StoreResult<Vec<Hit>> {
        let open = self.shared.open_folder();
        let folder = open.as_deref().filter(|_| is_only_here);
        let moments = self.shared.store().search(text, folder, limit * 3)?;
        let mut hits = Vec::new();
        for moment in moments {
            if hits.len() == limit {
                break;
            }
            let mut places = self.shared.store().places(&moment.fingerprint)?;
            places.retain(|place| place.path.exists());
            let is_in_open = |place: &Place| Some(&place.project_folder) == open.as_ref();
            let here = places.iter().position(is_in_open);
            if places.is_empty() {
                continue;
            }
            hits.push(Hit {
                moment,
                place: places.swap_remove(here.unwrap_or(0)),
                is_here: here.is_some(),
            });
        }
        Ok(hits)
    }

    /// Stores what is on screen in a file of a project, so that a search finds it at once.
    pub fn describe(&self, path: &Path, notes: &[Note]) -> io::Result<()> {
        let fingerprint = Fingerprint::of(path)?;
        // A clip that no scan has seen has no place, and the next one would forget its notes.
        self.shared.scan_soon();
        self.settle();
        let stored = self.shared.store().put_notes(fingerprint.as_str(), notes);
        stored.map_err(io::Error::other)?;
        self.shared.publish_change();
        Ok(())
    }

    /// The places of a clip.
    pub fn places(&self, fingerprint: &str) -> StoreResult<Vec<Place>> {
        self.shared.store().places(fingerprint)
    }

    /// Waits for the scans that were asked for so far.
    pub fn settle(&self) {
        let (done, is_done) = channel();
        self.shared.send(Message::Settle(done));
        let _ = is_done.recv();
    }

    /// Nothing is told after it.
    pub fn close(&self) {
        self.shared.state().is_closed = true;
        self.shared.send(Message::Close);
        let thread = lock(&self.thread).take();
        if thread.is_some_and(|thread| thread.join().is_err()) {
            tracing::error!("the footage index had panicked");
        }
    }
}

impl Drop for Indexer {
    fn drop(&mut self) {
        self.close();
    }
}

impl Shared {
    fn work(&self, messages: &Receiver<Message>) {
        let mut scan_at: Option<Instant> = None;
        loop {
            let message = match scan_at {
                None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => messages.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match message {
                Ok(Message::Scan) => {
                    scan_at.get_or_insert_with(|| Instant::now() + self.surroundings.scan_delay);
                }
                Ok(Message::Advance) => self.advance(),
                Ok(Message::Settle(done)) => {
                    if scan_at.take().is_some() {
                        self.scan();
                    }
                    let _ = done.send(());
                }
                Err(RecvTimeoutError::Timeout) => {
                    scan_at = None;
                    self.scan();
                }
                Ok(Message::Close) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn scan_soon(&self) {
        self.send(Message::Scan);
    }

    fn send(&self, message: Message) {
        // It fails when the index is closed, and then there is nothing to do any more.
        let _ = self.wake.send(message);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    fn open_folder(&self) -> Option<PathBuf> {
        let state = self.state();
        state.open.as_ref().map(|open| open.folder.clone())
    }

    fn status(&self) -> Status {
        let counts = self.store().counts(self.open_folder().as_deref());
        let counts = warned(counts);
        let state = self.state();
        let run = state.run.as_ref();
        let job_progress = run.map_or(0.0, |run| run.progress);
        let done = f64::from(counts.indexed) + job_progress;
        Status {
            is_running: run.is_some(),
            counts,
            failed: state.failed.len(),
            progress: if counts.clips == 0 {
                0.0
            } else {
                (done / f64::from(counts.clips)).min(1.0)
            },
            current: run.and_then(|run| run.current.clone()),
            waits_for: run.and_then(|run| run.waits_for),
            error: state.last_failure.clone(),
            revision: state.revision,
        }
    }

    fn publish(&self) {
        let status = self.status();
        if !self.state().is_closed {
            (self.surroundings.on_status)(status);
        }
    }

    /// Says that a search may find something else.
    fn publish_change(&self) {
        self.state().revision += 1;
        self.publish();
    }
}

fn warned<T: Default>(result: StoreResult<T>) -> T {
    result.unwrap_or_else(|error| {
        tracing::warn!("the footage index: {error}");
        T::default()
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
