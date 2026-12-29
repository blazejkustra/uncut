//! Brings files into the open project, one job at a time: looks at each file, adds them in one
//! edit and then makes their posters. Footage stays where it is.

mod adopt;
mod canvas;
mod folders;
mod job;
mod luts;
mod names;
mod place;
mod subtitles;
mod takes;
mod timelines;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Sender, bounded};
use serde_json::Value;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uncut_media::tools::Tools;
use uncut_model::{Media, MediaSource, Project, ProjectLut};
use uncut_protocol::{
    Answer, DropPlace, FailedFile, Import, ImportJob, ImportPhase, ImportStarted,
    ImportedSubtitles, ImportedTimeline, Refusal, SkippedFile,
};
use uuid::Uuid;

pub(crate) use adopt::stored_path;
pub(crate) use adopt::{Adopted, Adoption, NotAdopted};
pub(crate) use takes::{AddedTake, NewTake, TakeFile};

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
    Import(Box<Request>, Option<Tell>),
    Stop,
}

struct Request {
    job: String,
    opening: OpeningId,
    paths: Vec<String>,
    /// Where on the timeline they were dropped.
    place: Option<DropPlace>,
    /// For the one file that Uncut itself brings in.
    brought: Option<Brought>,
    /// The turn of an agent that asked. The edit is a part of it.
    turn: Option<TurnImport>,
}

/// How an agent's files come in.
#[derive(Clone, Debug, Default)]
pub(crate) struct TurnImport {
    pub turn: String,
    /// For a single file.
    pub name: Option<String>,
    /// Files in the project's folder are named from there.
    pub is_relative: bool,
    /// Nothing is added once it is cancelled.
    pub work: CancellationToken,
}

/// What Uncut knows of a file that it brings into the project.
#[derive(Clone)]
pub(crate) struct Brought {
    pub name: String,
    /// With the module that brought it.
    pub source: MediaSource,
}

impl Brought {
    /// Fields without a value are left out.
    pub fn new<const N: usize>(
        name: String,
        module: &str,
        fields: [(&str, Option<Value>); N],
    ) -> Self {
        let mut source = MediaSource::new(module.to_owned());
        let fields = fields.into_iter();
        let fields = fields.filter_map(|(name, value)| Some((name.to_owned(), value?)));
        source.extra.extend(fields);
        Self { name, source }
    }
}

/// What an import brought, for the one who asked.
#[derive(Debug, Default)]
pub(crate) struct Came {
    /// The revision and the project after it. None when nothing was added.
    pub edit: Option<(i64, Arc<Project>)>,
    pub media: Vec<Media>,
    pub subtitles: Vec<ImportedSubtitles>,
    pub luts: Vec<Arc<ProjectLut>>,
    pub timeline: Option<ImportedTimeline>,
    pub skipped: Vec<SkippedFile>,
    pub failed: Vec<FailedFile>,
}

/// What became of a file that was brought.
#[derive(Debug)]
pub(crate) struct Taken {
    /// None when it was there already, or couldn't be used.
    pub media: Option<Media>,
    /// Why there is none, in words.
    pub problem: Option<String>,
}

type Tell = oneshot::Sender<Result<Came, String>>;

impl Taken {
    fn of(came: Came) -> Self {
        let failed = came.failed.into_iter().next().map(|file| file.message);
        let skipped = came.skipped.into_iter().next().map(|file| file.reason);
        Self {
            media: came.media.into_iter().next(),
            problem: failed.or(skipped),
        }
    }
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
                        Message::Import(mut request, tell) => {
                            request.paths = folders::opened(request.paths);
                            importer.run(&request, tell);
                        }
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
        let jobs = Arc::clone(&self.jobs);
        let queue = self.queue.clone();
        self.project.ask(move |desk| {
            let opening = desk.opening();
            let opening = opening.ok_or_else(refusals::no_project_to_import_into)?;
            let job = queued(&opening, import.paths.len());
            let id = job.id.clone();
            let request = Request {
                job: id.clone(),
                opening,
                paths: import.paths,
                place: import.drop,
                brought: None,
                turn: None,
            };
            put(&jobs, &queue, job, request, None)?;
            Ok(ImportStarted { job_id: id })
        })
    }

    /// Adds a file with a name and a source of its own to the project it was made for. Answers when
    /// it is there, before it has a poster.
    pub async fn bring(
        &self,
        opening: OpeningId,
        path: PathBuf,
        brought: Brought,
        place: Option<DropPlace>,
    ) -> Result<Taken, String> {
        let job = ImportJob {
            agent: Some(true),
            ..queued(&opening, 1)
        };
        let (tell, told) = oneshot::channel();
        let request = Request {
            job: job.id.clone(),
            opening,
            paths: vec![path.display().to_string()],
            place,
            brought: Some(brought),
            turn: None,
        };
        self.wait_for(job, request, tell, told).await.map(Taken::of)
    }

    /// Adds files for a turn of an agent, as an edit of that turn.
    pub async fn import_for(
        &self,
        opening: OpeningId,
        paths: Vec<String>,
        turn: TurnImport,
        brought: Option<Brought>,
    ) -> Result<Came, String> {
        let job = ImportJob {
            agent: Some(true),
            ..queued(&opening, paths.len())
        };
        let (tell, told) = oneshot::channel();
        let request = Request {
            job: job.id.clone(),
            opening,
            paths,
            place: None,
            brought,
            turn: Some(turn),
        };
        self.wait_for(job, request, tell, told).await
    }

    async fn wait_for(
        &self,
        job: ImportJob,
        request: Request,
        tell: Tell,
        told: oneshot::Receiver<Result<Came, String>>,
    ) -> Result<Came, String> {
        let put = put(&self.jobs, &self.queue, job, request, Some(tell));
        put.map_err(|refusal| refusal.message)?;
        let stopped = |_| Err("Uncut is closing.".to_string());
        told.await.unwrap_or_else(stopped)
    }

    /// The running import ends after the file it is at.
    pub fn stop(&self) {
        self.is_stopping.store(true, Ordering::Relaxed);
        let _ = self.queue.send(Message::Stop);
    }
}

fn put(
    jobs: &Jobs,
    queue: &Sender<Message>,
    job: ImportJob,
    request: Request,
    tell: Option<Tell>,
) -> Result<(), Refusal> {
    if queue.is_full() {
        return Err(refusals::busy());
    }
    jobs.update(|jobs| add(jobs, job));
    let sent = queue.try_send(Message::Import(Box::new(request), tell));
    sent.map_err(|_| refusals::closing())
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
