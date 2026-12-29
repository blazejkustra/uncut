//! The jobs. An analysis runs only when someone asks for it, at most two at a time and one
//! transcript, and none begins while an export runs.

mod entry;
mod work;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use uncut_compat::trouble;
use uncut_media::tools::{Hold, Tools};
use uuid::Uuid;

pub use self::entry::{AnalysisJob, JobPhase, Outcome, Requested, Stage, Target, TargetKind, Wish};
use self::entry::{Entries, Entry, Wanted};
use self::work::Work;
use crate::analyzer::Analyzer;
use crate::cache::{Cache, Fingerprint, now};
use crate::models::Models;
use crate::transcript::ANY_LANGUAGE;

const AT_ONCE: usize = 2;
const FINISHED_KEPT: usize = 20;
const TIME_TO_STOP: Duration = Duration::from_millis(800);

type Listener = dyn Fn(&[AnalysisJob]) + Send + Sync;

/// What the queue has to know from its surroundings.
pub struct Surroundings {
    pub tools: Tools,
    pub models: Models,
    /// Where `whisper-cli` is, looked up when it's needed.
    pub find_whisper: Box<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    /// Hears of every change of the jobs, in order.
    pub on_change: Box<Listener>,
    /// Whether an export runs right now.
    pub is_export_busy: Box<dyn Fn() -> bool + Send + Sync>,
    /// Whether a project is still the open one.
    pub is_open: Box<dyn Fn(&Path) -> bool + Send + Sync>,
}

/// Clones are the same queue.
#[derive(Clone)]
pub struct Queue {
    shared: Arc<Shared>,
}

struct Shared {
    surroundings: Surroundings,
    /// Makes the jobs that run wait.
    hold: Hold,
    entries: Mutex<Entries>,
    /// Woken when a job ends.
    ended: Condvar,
}

impl Queue {
    pub fn new(surroundings: Surroundings) -> Self {
        Self {
            shared: Arc::new(Shared {
                surroundings,
                hold: Hold::default(),
                entries: Mutex::default(),
                ended: Condvar::new(),
            }),
        }
    }

    /// Asks for a result. It's there at once when it's cached or when there is nothing to analyse,
    /// joins a job that makes the same one, or gets a job of its own. Reads the file, so it isn't
    /// for a thread that mustn't wait.
    pub fn request(&self, target: &Target, analyzer: Analyzer, wish: Wish) -> Requested {
        let requested = self.request_to_wait_for(target, analyzer, wish);
        if let Some(job) = &requested.job {
            self.shared.lock().want(&job.id);
        }
        requested
    }

    /// The same for someone who may call `give_up` while they wait.
    pub fn request_to_wait_for(
        &self,
        target: &Target,
        analyzer: Analyzer,
        wish: Wish,
    ) -> Requested {
        if let Some(result) = nothing_in(target, analyzer) {
            return Requested::settled(Outcome::Done {
                result: Arc::new(result),
                is_cached: false,
            });
        }
        let mut wanted = Wanted {
            target,
            analyzer,
            wish: Wish {
                language: wish.language.filter(|language| *language != ANY_LANGUAGE),
                ..wish
            },
            fingerprint: None,
        };
        {
            let mut entries = self.shared.lock();
            if entries.is_closed {
                return Requested::settled(Outcome::Cancelled);
            }
            if let Some(joined) = self.join(&mut entries, &wanted) {
                return joined;
            }
        }
        let fingerprint = match Fingerprint::of(&target.path) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                let why = unreadable_file(&target.path, &error);
                return Requested::settled(Outcome::Failed(why));
            }
        };
        let cache = Cache::of(&target.project, fingerprint);
        let cached = cache.read(analyzer);
        if let Some(result) = cached.filter(|result| wanted.is_answered_by(result)) {
            return Requested::settled(Outcome::Done {
                result: Arc::new(result),
                is_cached: true,
            });
        }

        let mut entries = self.shared.lock();
        let is_open = (self.shared.surroundings.is_open)(&target.project);
        if entries.is_closed || !is_open {
            return Requested::settled(Outcome::Cancelled);
        }
        wanted.fingerprint = Some(cache.fingerprint());
        if let Some(joined) = self.join(&mut entries, &wanted) {
            return joined;
        }
        let entry = self.new_entry(target, analyzer, wish.language, cache.clone());
        let requested = entry.requested();
        entries.add(entry, FINISHED_KEPT);
        self.shared.tell(&entries);
        self.pump(&mut entries);
        requested
    }

    fn join(&self, entries: &mut Entries, wanted: &Wanted) -> Option<Requested> {
        let entry = entries.find(wanted)?;
        let is_new = !entry.job.media_ids.contains(&wanted.target.media);
        if is_new {
            entry.job.media_ids.push(wanted.target.media.clone());
        }
        let requested = entry.requested();
        if is_new {
            self.shared.tell(entries);
        }
        Some(requested)
    }

    fn new_entry(
        &self,
        target: &Target,
        analyzer: Analyzer,
        language: Option<&str>,
        cache: Cache,
    ) -> Entry {
        let job = AnalysisJob {
            id: Uuid::new_v4().to_string(),
            project: target.project.clone(),
            media: target.media.clone(),
            media_ids: vec![target.media.clone()],
            analyzer,
            phase: JobPhase::Queued,
            progress: 0.0,
            waits_for_export: self.shared.is_export_busy(),
            stage: None,
            error: None,
            started_at: now(),
            finished_at: None,
        };
        Entry::new(job, target.clone(), language.map(str::to_owned), cache)
    }

    pub fn jobs(&self) -> Vec<AnalysisJob> {
        self.shared.lock().jobs()
    }

    /// Stops a job, which leaves nothing behind. One that waits is over at once.
    pub fn cancel(&self, id: &str) {
        self.cancel_where(|entry| entry.job.id == id);
    }

    /// Stops a job that nobody waits for any more, unless somebody wants its result all the same.
    pub fn give_up(&self, id: &str) {
        self.cancel_where(|entry| entry.job.id == id && !entry.is_wanted && !entry.is_waited_for());
    }

    /// Stops the jobs of every project but this one.
    pub fn keep_only(&self, project: Option<&Path>) {
        self.cancel_where(|entry| project != Some(&entry.target.project));
    }

    fn cancel_where(&self, is_meant: impl Fn(&Entry) -> bool) {
        let mut entries = self.shared.lock();
        if entries.cancel_where(is_meant) {
            self.shared.tell(&entries);
        }
    }

    /// An export began or ended. What waits says so, and goes on after the last one.
    pub fn exports_changed(&self) {
        let is_busy = self.shared.is_export_busy();
        let mut entries = self.shared.lock();
        if entries.set_waiting_for_export(is_busy) {
            self.shared.tell(&entries);
        }
        self.pump(&mut entries);
    }

    /// Makes the jobs that run stand still, and lets them go on: playback and exports come first.
    pub fn hold(&self, is_held: bool) {
        self.shared.hold.set(is_held);
    }

    /// Cancels everything, for the end of the program, and waits a moment for what runs, so that no
    /// other program is left behind. Nothing begins after it.
    pub fn close(&self) {
        let mut entries = self.shared.lock();
        entries.is_closed = true;
        if entries.cancel_where(|_| true) {
            self.shared.tell(&entries);
        }
        let is_running = |entries: &mut Entries| entries.is_running();
        drop(
            self.shared
                .ended
                .wait_timeout_while(entries, TIME_TO_STOP, is_running),
        );
    }

    /// Begins what may begin.
    fn pump(&self, entries: &mut Entries) {
        if entries.is_closed || self.shared.is_export_busy() {
            return;
        }
        while let Some(entry) = entries.next_to_run(AT_ONCE) {
            entry.job.phase = JobPhase::Running;
            entry.job.waits_for_export = false;
            let work = Work::of(entry);
            self.shared.tell(entries);
            let queue = self.clone();
            thread::spawn(move || {
                let outcome = work.run(&queue.shared);
                queue.finish(&work.id, outcome);
            });
        }
    }

    fn finish(&self, id: &str, outcome: Outcome) {
        let mut entries = self.shared.lock();
        entries.finish(id, outcome);
        self.shared.tell(&entries);
        self.pump(&mut entries);
        self.shared.ended.notify_all();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_export_busy(&self) -> bool {
        (self.surroundings.is_export_busy)()
    }

    /// Called under the lock, so changes are heard in their order.
    fn tell(&self, entries: &Entries) {
        (self.surroundings.on_change)(&entries.jobs());
    }

    /// Changes a job that runs, unless it was cancelled meanwhile.
    fn update(&self, id: &str, change: impl FnOnce(&mut AnalysisJob)) {
        let mut entries = self.lock();
        if let Some(entry) = entries.running(id) {
            change(&mut entry.job);
            self.tell(&entries);
        }
    }
}

/// The result for a file whose probe already says that there is nothing to analyse.
fn nothing_in(target: &Target, analyzer: Analyzer) -> Option<Value> {
    let is_silent = target.kind == TargetKind::Image || target.has_sound == Some(false);
    match analyzer {
        Analyzer::Video => (target.kind != TargetKind::Video).then(|| json!({ "hasVideo": false })),
        _ => is_silent.then(|| json!({ "hasAudio": false })),
    }
}

fn unreadable_file(path: &Path, error: &std::io::Error) -> String {
    let path = path.display();
    match error.kind() {
        ErrorKind::NotFound => format!("The file isn't there any more: {path}"),
        ErrorKind::PermissionDenied => format!("Uncut isn't allowed to read {path}."),
        _ => trouble::sentence(error),
    }
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let entries = self.shared.lock();
        formatter
            .debug_struct("Queue")
            .field("entries", &*entries)
            .finish()
    }
}
