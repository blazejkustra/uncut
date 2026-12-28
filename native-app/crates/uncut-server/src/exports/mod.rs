//! Makes videos of the open project, one at a time, each in a process of its own. A job outlives the
//! connection that asked for it.

mod checks;
mod child;
mod loudness;
mod movie;
mod order;
mod review_page;
mod size;
mod system;
mod worker;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use uncut_media::tools::Tools;
use uncut_media::{Cancel, Encoders};
use uncut_model::Project;
use uncut_protocol::{
    Answer, Export, ExportEncoder, ExportJob, ExportPhase, ExportStarted, ExportStep,
    ExportStepKind, Refusal,
};

use self::checks::{Accepted, Checks};
use self::loudness::Questions;
use self::order::{Told, WorkOrder, codec_of, encoder_of, name_of};
use crate::copies::{Copies, NoCopy, Pins};
use crate::refusals;
use crate::service::{Core, Hub, Order, ShownProject};
use crate::telemetry::{self, Telemetry};

pub(crate) use self::loudness::measure_loudness;
pub(crate) use self::movie::{Drawer, Movie};
pub(crate) use self::order::Stage;
pub(crate) use self::size::{measure_size, stop_measuring};
pub(crate) use self::system::platform_with;
pub use self::worker::run_as_export_worker;

const FINISHED_KEPT: usize = 10;
/// Past this, new exports are refused as busy.
const MOST_WAITING: usize = 64;
/// How often clients hear how far the pictures and the steps before them are.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
const STEP_EVERY: Duration = Duration::from_millis(500);
/// A video is done only once it has its name.
const ALMOST_DONE: f64 = 0.999;
/// Before this share the time left is a guess.
const FIRST_ESTIMATE: f64 = 0.02;

type Jobs = Arc<Hub<Vec<ExportJob>>>;

pub(crate) struct Exports {
    jobs: Jobs,
    tools: Tools,
    encoders: Vec<Arc<dyn Encoders>>,
    queue: Sender<Message>,
    /// The jobs that aren't over. Held while one is checked, so that no two get the same file.
    open: Mutex<HashMap<String, Open>>,
    loudness: Questions,
    sizes: Questions,
    /// What runs the workers.
    program: PathBuf,
}

struct Open {
    output: PathBuf,
    cancel: Cancel,
    has_begun: bool,
}

enum Message {
    Export(Box<Work>),
    Stop,
}

struct Work {
    job: String,
    order: WorkOrder,
    project: Arc<Project>,
    encoder: Option<ExportEncoder>,
    cancel: Cancel,
}

/// Asks for an export of the project as it is now.
pub(crate) fn start(core: &Arc<Core>, asked: Export) -> Answer<ExportStarted> {
    let exports = Arc::clone(&core.exports);
    core.with_project(checks::no_project, move |open| exports.begin(&open, &asked))
}

/// The same for an agent. The user sees who asked.
pub(crate) fn start_for_agent(
    core: &Arc<Core>,
    opening: u64,
    asked: Export,
) -> Answer<ExportStarted> {
    let (exports, runtime) = (Arc::clone(&core.exports), core.runtime.clone());
    let project = core.project.ask(move |desk| desk.project_of(opening));
    Box::pin(async move {
        let project = project.await?;
        let working = runtime.spawn_blocking(move || {
            let started = exports.begin(&project, &asked)?;
            exports.update(&started.job_id, |job| job.agent = Some(true));
            Ok(started)
        });
        working.await.map_err(|_| refusals::closing())?
    })
}

/// Whether an export runs or waits.
pub(crate) fn is_busy(jobs: &[ExportJob]) -> bool {
    !jobs.iter().all(is_over)
}

impl Exports {
    pub fn start(
        copies: Arc<Copies>,
        tools: Tools,
        program: PathBuf,
        order: &Arc<Order>,
        telemetry: Telemetry,
    ) -> io::Result<(Arc<Self>, JoinHandle<()>)> {
        let (queue, waiting) = unbounded();
        let exports = Arc::new(Self {
            jobs: Hub::new(order, Vec::new()),
            encoders: system::encoders(&tools),
            tools: tools.clone(),
            queue,
            open: Mutex::default(),
            loudness: Questions::default(),
            sizes: Questions::default(),
            program: program.clone(),
        });
        let line = Line {
            exports: Arc::clone(&exports),
            copies,
            program,
            tools,
            telemetry,
        };
        let thread = thread::Builder::new()
            .name("uncut-export".to_string())
            .spawn(move || line.run(&waiting))?;
        Ok((exports, thread))
    }

    pub fn tools(&self) -> &Tools {
        &self.tools
    }

    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    fn begin(&self, project: &ShownProject, asked: &Export) -> Result<ExportStarted, Refusal> {
        let mut open = self.open();
        if open.len() >= MOST_WAITING {
            return Err(refusals::busy());
        }
        let checks = Checks {
            encoders: &self.encoders,
            tools: &self.tools,
            in_use: open.values().map(|open| open.output.clone()).collect(),
        };
        let Accepted {
            job,
            order,
            project,
        } = checks.accept(project, asked)?;
        let encoder = checks.encoder_for(codec_of(order.codec), encoder_of(order.encoder));
        let (id, cancel) = (job.id.clone(), Cancel::default());
        let work = Work {
            job: id.clone(),
            encoder: encoder.map(name_of),
            cancel: cancel.clone(),
            order,
            project,
        };
        let output = work.order.output.clone();
        let waiting = Open {
            output,
            cancel,
            has_begun: false,
        };
        open.insert(id.clone(), waiting);
        self.sizes.cancel();
        self.jobs.update(|jobs| add(jobs, job));
        let sent = self.queue.send(Message::Export(Box::new(work)));
        sent.map_err(|_| refusals::closing())?;
        Ok(ExportStarted { job_id: id })
    }

    /// A job that waits is over at once. One that runs is once it has cleaned up.
    pub fn cancel(&self, id: &str) {
        let mut open = self.open();
        let Some(asked) = open.get(id) else {
            return;
        };
        asked.cancel.cancel();
        if !asked.has_begun {
            open.remove(id);
            self.update(id, |job| {
                job.phase = ExportPhase::Cancelled;
                job.finished_at = Some(now());
            });
        }
    }

    /// What runs is cancelled, and what waits doesn't begin.
    pub fn stop(&self) {
        self.loudness.stop();
        self.sizes.stop();
        for open in self.open().values() {
            open.cancel.cancel();
        }
        let _ = self.queue.send(Message::Stop);
    }

    fn open(&self) -> MutexGuard<'_, HashMap<String, Open>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every client hears of it, so only for a change.
    fn update(&self, id: &str, change: impl FnOnce(&mut ExportJob)) {
        self.jobs.update(|jobs| {
            if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                change(job);
            }
        });
    }
}

/// The thread that lets the exports through one after another.
struct Line {
    exports: Arc<Exports>,
    copies: Arc<Copies>,
    program: PathBuf,
    tools: Tools,
    telemetry: Telemetry,
}

impl Line {
    fn run(&self, waiting: &Receiver<Message>) {
        for message in waiting {
            match message {
                Message::Export(work) => self.export(&work),
                Message::Stop => break,
            }
        }
    }

    fn export(&self, work: &Work) {
        if !self.leaves_the_queue(work) {
            return;
        }
        let begun = Instant::now();
        let mut news = News::new(&self.exports, work);
        let told = self.make(work, &mut news);
        let stage = match &told {
            Told::Failed { at, .. } => *at,
            _ => Stage::default(),
        };
        self.exports.open().remove(&work.job);
        self.exports.update(&work.job, |job| {
            finish(job, told);
            job.finished_at = Some(now());
            job.elapsed_seconds = Some((begun.elapsed().as_secs_f64() * 10.0).round() / 10.0);
            let event = telemetry::exported(job, begun.elapsed(), stage);
            self.telemetry.tell(event);
        });
    }

    fn make(&self, work: &Work, news: &mut News) -> Told {
        let _backwards = match self.ready_backwards(work, news) {
            Ok(pins) => pins,
            Err(NoCopy::Cancelled) => return Told::Cancelled,
            Err(NoCopy::Failed(message)) => {
                return Told::Failed {
                    message,
                    at: Stage::Encode,
                };
            }
        };
        match self.ready_vision(work, news) {
            Ok(()) => {}
            Err(NoCopy::Cancelled) => return Told::Cancelled,
            Err(NoCopy::Failed(message)) => {
                return Told::Failed {
                    message,
                    at: Stage::Encode,
                };
            }
        }
        child::run(
            &self.program,
            &self.tools.path(),
            &work.order,
            &work.cancel,
            child::Patience::default(),
            |told| news.tell(told),
        )
    }

    /// Makes what reversed clips read and the preview has no copy of yet.
    fn ready_backwards(&self, work: &Work, news: &mut News) -> Result<Pins, NoCopy> {
        let mut on_next = |done: usize, all: usize| {
            let step = ExportStep {
                kind: ExportStepKind::Reverse,
                done: Some(done as f64),
                total: Some(all as f64),
            };
            news.tell(Told::Preparing { step });
        };
        let folder = &work.order.folder;
        self.copies
            .ready_backwards(folder, &work.project, &work.cancel, &mut on_next)
    }

    /// Has people and faces found that the preview hasn't got to yet.
    fn ready_vision(&self, work: &Work, news: &mut News) -> Result<(), NoCopy> {
        let mut on_next = |kind: ExportStepKind, done: usize, all: usize| {
            let step = ExportStep {
                kind,
                done: Some(done as f64),
                total: Some(all as f64),
            };
            news.tell(Told::Preparing { step });
        };
        let folder = &work.order.folder;
        self.copies
            .ready_vision(folder, &work.project, &work.cancel, &mut on_next)
    }

    /// False for a job that was cancelled while it waited.
    fn leaves_the_queue(&self, work: &Work) -> bool {
        let mut open = self.exports.open();
        let Some(waiting) = open.get_mut(&work.job) else {
            return false;
        };
        waiting.has_begun = true;
        self.exports.update(&work.job, |job| {
            job.phase = ExportPhase::Preparing;
            job.started_at = now();
        });
        true
    }
}

fn finish(job: &mut ExportJob, told: Told) {
    match told {
        Told::Done { encoder, warnings } => {
            job.phase = ExportPhase::Done;
            job.progress = 1.0;
            job.eta_seconds = Some(0.0);
            job.encoder = Some(encoder);
            if !warnings.is_empty() {
                job.warnings.get_or_insert_default().extend(warnings);
            }
        }
        Told::Cancelled => job.phase = ExportPhase::Cancelled,
        Told::Failed { message, .. } => {
            tracing::error!("export {} failed: {message}", job.id);
            job.phase = ExportPhase::Failed;
            job.error = Some(message);
        }
        Told::Preparing { .. } | Told::Rendering { .. } | Told::Measured { .. } => {}
    }
}

/// Passes on what an export tells, no more often than somebody can read.
struct News<'a> {
    exports: &'a Exports,
    work: &'a Work,
    last: Option<Instant>,
    is_rendering: bool,
}

impl<'a> News<'a> {
    fn new(exports: &'a Exports, work: &'a Work) -> Self {
        Self {
            exports,
            work,
            last: None,
            is_rendering: false,
        }
    }

    fn is_due(&mut self, every: Duration) -> bool {
        let is_due = self.last.is_none_or(|last| last.elapsed() >= every);
        if is_due {
            self.last = Some(Instant::now());
        }
        is_due
    }

    /// What a cancelled export still does until it has stopped is nobody's news.
    fn tell(&mut self, told: Told) {
        if self.work.cancel.is_cancelled() {
            return;
        }
        match told {
            Told::Preparing { step } => {
                let is_edge = step.done.is_none_or(|done| done <= 1.0) || step.done == step.total;
                if self.is_due(STEP_EVERY) || is_edge {
                    self.update(|job| job.step = Some(step));
                }
            }
            Told::Rendering { progress, eta } => {
                self.begin_rendering();
                if progress <= 0.0 || !self.is_due(PROGRESS_EVERY) {
                    return;
                }
                let eta = eta.filter(|_| progress > FIRST_ESTIMATE);
                self.update(|job| {
                    job.progress = progress.min(ALMOST_DONE);
                    job.eta_seconds =
                        eta.map_or(job.eta_seconds, |eta| Some(eta.as_secs_f64().round()));
                });
            }
            Told::Done { .. } | Told::Measured { .. } | Told::Cancelled | Told::Failed { .. } => {}
        }
    }

    fn begin_rendering(&mut self) {
        if self.is_rendering {
            return;
        }
        self.is_rendering = true;
        let encoder = self.work.encoder;
        self.update(|job| job.encoder = encoder);
        self.update(|job| {
            job.phase = ExportPhase::Rendering;
            job.progress = 0.0;
        });
    }

    fn update(&self, change: impl FnOnce(&mut ExportJob)) {
        self.exports.update(&self.work.job, change);
    }
}

/// Puts the finished jobs behind those that still run, and forgets the oldest of them.
fn add(jobs: &mut Vec<ExportJob>, job: ExportJob) {
    let (finished, mut kept): (Vec<_>, Vec<_>) = jobs.drain(..).partition(is_over);
    let forgotten = finished.len().saturating_sub(FINISHED_KEPT);
    kept.extend(finished.into_iter().skip(forgotten));
    kept.push(job);
    *jobs = kept;
}

fn is_over(job: &ExportJob) -> bool {
    matches!(
        job.phase,
        ExportPhase::Done | ExportPhase::Failed | ExportPhase::Cancelled
    )
}

fn now() -> String {
    let now = jiff::Timestamp::now();
    now.strftime("%Y-%m-%dT%H:%M:%S.%3fZ").to_string()
}
