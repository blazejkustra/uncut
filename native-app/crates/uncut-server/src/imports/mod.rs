//! Brings files into the open project, one job at a time: looks at each file, adds them in one
//! edit and then makes their posters. Footage stays where it is.

mod canvas;
mod job;
mod names;
mod subtitles;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Sender, bounded};
use uncut_media::tools::Tools;
use uncut_protocol::{Answer, Import, ImportJob, ImportPhase, ImportStarted, Refusal};
use uuid::Uuid;

use crate::refusals;
use crate::service::{Hub, OpeningId, Order, ProjectThread};

const FINISHED_KEPT: usize = 10;
/// Past this, new imports are refused as busy.
const MOST_WAITING: usize = 64;

pub(crate) struct Imports {
    jobs: Jobs,
    project: ProjectThread,
    queue: Sender<Message>,
    is_stopping: Arc<AtomicBool>,
}

type Jobs = Arc<Hub<Vec<ImportJob>>>;

enum Message {
    Import(Request),
    Stop,
}

struct Request {
    job: String,
    opening: OpeningId,
    paths: Vec<String>,
}

impl Imports {
    pub fn start(
        tools: Tools,
        order: &Arc<Order>,
        project: ProjectThread,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        let (queue, waiting) = bounded(MOST_WAITING);
        let jobs = Hub::new(order, Vec::new());
        let is_stopping = Arc::new(AtomicBool::new(false));
        let importer = job::Importer {
            tools,
            jobs: Arc::clone(&jobs),
            project: project.clone(),
            is_stopping: Arc::clone(&is_stopping),
        };
        let thread = thread::Builder::new()
            .name("uncut-import".to_string())
            .spawn(move || {
                for message in waiting {
                    match message {
                        Message::Import(request) => importer.run(&request),
                        Message::Stop => break,
                    }
                }
            })?;
        let imports = Self {
            jobs,
            project,
            queue,
            is_stopping,
        };
        Ok((imports, thread))
    }

    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// Answers with the job as soon as it waits.
    pub fn begin(&self, import: Import) -> Answer<ImportStarted> {
        if import.drop.is_some() {
            return Box::pin(async { Err(drop_not_available()) });
        }
        let jobs = Arc::clone(&self.jobs);
        let queue = self.queue.clone();
        self.project.ask(move |desk| {
            let opening = desk.opening();
            let opening = opening.ok_or_else(refusals::no_project_to_import_into)?;
            let job = queued(&opening, import.paths.len());
            let id = job.id.clone();
            if queue.is_full() {
                return Err(refusals::busy());
            }
            jobs.update(|jobs| add(jobs, job));
            let request = Request {
                job: id.clone(),
                opening,
                paths: import.paths,
            };
            let sent = queue.try_send(Message::Import(request));
            sent.map_err(|_| refusals::closing())?;
            Ok(ImportStarted { job_id: id })
        })
    }

    /// The running import ends after the file it is at.
    pub fn stop(&self) {
        self.is_stopping.store(true, Ordering::Relaxed);
        let _ = self.queue.send(Message::Stop);
    }
}

fn drop_not_available() -> Refusal {
    Refusal {
        message: "Files can't be dropped on the timeline in this version of Uncut. Import them, \
                  then add them from the library."
            .to_string(),
        ..Refusal::not_available("media.import")
    }
}

fn queued(opening: &OpeningId, total: usize) -> ImportJob {
    ImportJob {
        id: Uuid::new_v4().to_string(),
        project_dir: opening.folder.display().to_string(),
        total,
        phase: ImportPhase::Queued,
        probed: 0,
        posters_done: 0,
        posters_total: 0,
        result: None,
        error: None,
        agent: None,
    }
}

/// Puts the finished jobs behind those that still run, and forgets the oldest of them.
fn add(jobs: &mut Vec<ImportJob>, job: ImportJob) {
    let is_finished =
        |job: &ImportJob| matches!(job.phase, ImportPhase::Done | ImportPhase::Failed);
    let (finished, mut kept): (Vec<_>, Vec<_>) = jobs.drain(..).partition(is_finished);
    let forgotten = finished.len().saturating_sub(FINISHED_KEPT);
    kept.extend(finished.into_iter().skip(forgotten));
    kept.push(job);
    *jobs = kept;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_jobs_are_forgotten_past_ten() {
        let job = |id: &str, phase| ImportJob {
            id: id.to_string(),
            phase,
            project_dir: String::new(),
            total: 0,
            probed: 0,
            posters_done: 0,
            posters_total: 0,
            result: None,
            error: None,
            agent: None,
        };
        let mut jobs = vec![job("first", ImportPhase::Done)];
        jobs.push(job("running", ImportPhase::Probing));
        for number in 0..12 {
            add(&mut jobs, job(&number.to_string(), ImportPhase::Failed));
        }
        assert_eq!(jobs[0].id, "running");
        assert_eq!(jobs.len(), 1 + FINISHED_KEPT + 1);
        assert_eq!(jobs[1].id, "1");
    }
}
