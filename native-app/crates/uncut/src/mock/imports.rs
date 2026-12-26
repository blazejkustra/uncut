//! Imports that read nothing: each file takes a moment, then all of them are in the project.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use uncut_protocol::{ImportJob, ImportPhase, ImportResult, Subscription};

use super::client::Tell;

/// A file, at most this long for all of them.
const READS: Duration = Duration::from_millis(250);
const READS_ALL: Duration = Duration::from_millis(1500);

#[derive(Clone, Default)]
pub struct Imports(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    jobs: Vec<ImportJob>,
    listeners: Vec<(u64, Tell)>,
    next: u64,
}

impl Imports {
    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn tell(&self) {
        let (jobs, listeners) = self.with(|state| {
            let listeners: Vec<Tell> = state.listeners.iter().map(|it| it.1.clone()).collect();
            (state.jobs.clone(), listeners)
        });
        for tell in listeners {
            tell(Ok(Box::new(jobs.clone())));
        }
    }

    pub fn watch(&self, tell: Tell) -> Subscription {
        let (id, jobs) = self.with(|state| {
            state.next += 1;
            state.listeners.push((state.next, tell.clone()));
            (state.next, state.jobs.clone())
        });
        tell(Ok(Box::new(jobs)));
        let this = self.clone();
        Subscription(Some(Box::new(move || {
            this.with(|state| state.listeners.retain(|(listener, _)| *listener != id));
        })))
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut ImportJob)) {
        self.with(|state| {
            if let Some(job) = state.jobs.iter_mut().find(|job| job.id == id) {
                change(job);
            }
        });
        self.tell();
    }

    /// `add` puts the files into the project and says which it couldn't take.
    pub fn start(
        &self,
        project_dir: String,
        total: usize,
        add: impl FnOnce() -> Result<ImportResult, String> + Send + 'static,
    ) -> String {
        let id = self.with(|state| {
            let id = format!("import-{}", state.jobs.len() + 1);
            state.jobs.push(ImportJob {
                id: id.clone(),
                project_dir,
                total,
                phase: ImportPhase::Probing,
                probed: 0,
                posters_done: 0,
                posters_total: 0,
                result: None,
                error: None,
                agent: None,
            });
            id
        });
        self.tell();
        let (this, job) = (self.clone(), id.clone());
        thread::spawn(move || {
            let pause = READS.min(READS_ALL / total.max(1) as u32);
            for read in 1..=total {
                thread::sleep(pause);
                this.change(&job, |job| job.probed = read);
            }
            let added = add();
            this.change(&job, |job| match added {
                Ok(result) => {
                    job.phase = ImportPhase::Done;
                    job.result = Some(result);
                }
                Err(why) => {
                    job.phase = ImportPhase::Failed;
                    job.error = Some(why);
                }
            });
        });
        id
    }
}
