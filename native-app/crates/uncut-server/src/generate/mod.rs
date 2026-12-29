//! Making sounds and pictures for the open project, one job for each.

mod animate;
mod claude;
mod for_agents;
mod keys;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;
use uncut_core::plan::TakeKind;
use uncut_media::tools::Tools;
use uncut_media::trouble;
use uncut_plugins::Plugins;
use uncut_plugins::generators::{
    Addresses, GenerateError, GenerateReason, Generators, Keys, Made, Plan, Target, display_name,
    needs_key,
};
use uncut_protocol::{
    Answer, GenerateJob, GenerateKind, GeneratePhase, GenerateRequest, GenerateStarted, Refusal,
};
use uncut_store::{SecretStore, iso_now};
use uuid::Uuid;

use crate::exports::Drawer;
use crate::imports::{Adopted, Adoption, NotAdopted};
use crate::plugins::Programs;
use crate::refusals;
use crate::service::{Core, Hub, OpeningId, Order, ProjectThread};

pub use keys::KeyPlace;

const FINISHED_KEPT: usize = 10;
const NO_PROJECT: &str = "Open a project first: what's generated goes into its Media.";

type Jobs = Arc<Hub<Vec<GenerateJob>>>;

pub(crate) struct Making {
    generators: Arc<Generators>,
    jobs: Jobs,
    cancels: Mutex<HashMap<String, CancellationToken>>,
    tools: Tools,
    project: ProjectThread,
}

pub(crate) struct Start<'a> {
    pub plugins: Arc<Plugins>,
    pub programs: Arc<Programs>,
    pub addresses: Addresses,
    pub keys: Arc<dyn SecretStore>,
    pub tools: Tools,
    pub drawer: Drawer,
    pub project: ProjectThread,
    pub order: &'a Arc<Order>,
}

/// The project a job is for, as it was when the job started.
struct Destination {
    opening: OpeningId,
    canvas: (u32, u32),
}

impl Making {
    pub fn start(start: Start<'_>) -> Arc<Self> {
        let draws = Arc::new(claude::Claude::new(start.programs, start.drawer));
        let keys = Keys::new(start.keys);
        let generators = Generators::new(start.plugins, keys, start.addresses, Some(draws));
        Arc::new(Self {
            generators: Arc::new(generators),
            jobs: Hub::new(start.order, Vec::new()),
            cancels: Mutex::default(),
            tools: start.tools,
            project: start.project,
        })
    }

    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    pub fn cancel(&self, job: &str) {
        if let Some(cancel) = self.cancels().get(job) {
            cancel.cancel();
        }
    }

    /// Ends what is being made. Files that aren't finished are removed.
    pub fn stop(&self) {
        for cancel in self.cancels().values() {
            cancel.cancel();
        }
    }

    fn cancels(&self) -> MutexGuard<'_, HashMap<String, CancellationToken>> {
        self.cancels.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn begin(self: Arc<Self>, request: GenerateRequest) -> Result<GenerateStarted, Refusal> {
        let destination = self.destination().await?;
        let planned = self.generators.plan(&fields_of(&request)).await;
        let planned = planned.map_err(refusals::of_generate)?;
        if let Some(provider) = planned.provider
            && !self.generators.keys().has(provider).await
        {
            let message = format!("{}. Add it in Settings › Keys.", needs_key(provider));
            let error = GenerateError::new(GenerateReason::NeedsKey, message);
            return Err(refusals::of_generate(error));
        }
        let place = request.place_at;
        let place = place.filter(|frame| frame.is_finite() && *frame >= 0.0);
        let place = place.map(f64::floor);
        let job = waiting(&planned.plan, &destination, place);
        let id = job.id.clone();
        let cancel = CancellationToken::new();
        self.cancels().insert(id.clone(), cancel.clone());
        self.jobs.update(|jobs| add(jobs, job));
        let (making, job) = (Arc::clone(&self), id.clone());
        tokio::spawn(async move {
            making
                .run(&job, planned.plan, destination, place, &cancel)
                .await;
            making.cancels().remove(&job);
        });
        Ok(GenerateStarted { job_id: id })
    }

    async fn destination(&self) -> Result<Destination, Refusal> {
        let open = self.project.ask(|desk| {
            let canvas = desk.snapshot().ok().map(|open| open.project.canvas.clone());
            Ok(desk.opening().zip(canvas))
        });
        let (opening, canvas) = open.await?.ok_or_else(|| {
            refusals::of_generate(GenerateError::new(GenerateReason::NoProject, NO_PROJECT))
        })?;
        Ok(Destination {
            opening,
            canvas: (canvas.width as u32, canvas.height as u32),
        })
    }

    async fn run(
        self: &Arc<Self>,
        job: &str,
        plan: Plan,
        destination: Destination,
        place: Option<f64>,
        cancel: &CancellationToken,
    ) {
        let done = self.make(job, plan, destination, place, cancel).await;
        let is_cancelled = cancel.is_cancelled();
        let finish = |change: &mut dyn FnMut(&mut GenerateJob)| {
            self.update(job, |job| {
                job.status = None;
                change(job);
            });
        };
        match done {
            Ok((adopted, cost)) => {
                finish(&mut |job| {
                    job.phase = GeneratePhase::Done;
                    job.media_id = Some(adopted.media.id.clone());
                    job.name = Some(adopted.media.name.clone());
                    job.estimate = Some(cost);
                    job.placed = adopted.is_placed.then_some(true);
                });
                let tools = self.tools.clone();
                let poster = tokio::task::spawn_blocking(move || adopted.make_poster(&tools));
                let _ = poster.await;
            }
            Err(_) if is_cancelled => {
                finish(&mut |job| job.phase = GeneratePhase::Cancelled);
            }
            Err(message) => finish(&mut |job| {
                job.phase = GeneratePhase::Failed;
                job.error = Some(message.clone());
            }),
        }
    }

    async fn make(
        self: &Arc<Self>,
        job: &str,
        plan: Plan,
        destination: Destination,
        place: Option<f64>,
        cancel: &CancellationToken,
    ) -> Result<(Adopted, f64), String> {
        let (making, id) = (Arc::clone(self), job.to_string());
        let status = move |text: &str| {
            let status = Some(text.to_string());
            making.update(&id, |job| job.status = status);
        };
        let target = Target {
            project: destination.opening.folder.clone(),
            canvas: destination.canvas,
            cancel: cancel.clone(),
            status: Arc::new(status),
            sent: Arc::new(|| {}),
        };
        let made = self.generators.make(&plan, &target).await;
        let made = made.map_err(|error| error.message)?;
        if cancel.is_cancelled() {
            return Err("Cancelled.".into());
        }
        (target.status)("Adding it to Media…");
        let cost = made.cost;
        let place = place.map(|frame| (frame, take_of(plan.kind)));
        let adopted = self
            .adopt(plan, made, destination.opening, place, None)
            .await;
        let adopted =
            adopted.map_err(|problem| format!("It was made but couldn't be added: {problem}"))?;
        Ok((adopted, cost))
    }

    /// A file that was paid for stays in the project's folder also when the project was closed
    /// meanwhile.
    async fn adopt(
        &self,
        plan: Plan,
        made: Made,
        opening: OpeningId,
        at: Option<(f64, TakeKind)>,
        turn: Option<String>,
    ) -> Result<Adopted, String> {
        let adoption = Adoption {
            opening,
            path: made.file.path().to_path_buf(),
            source: source_of(&plan, &made),
            at,
            turn,
            name: Box::new(move |taken| display_name(plan.name.as_deref(), &plan.prompt, taken)),
        };
        let (tools, project) = (self.tools.clone(), self.project.clone());
        let adding = tokio::task::spawn_blocking(move || adoption.add(&tools, &project));
        match adding.await.map_err(|_| trouble::STOPPED.to_owned())? {
            Ok(adopted) => {
                made.file.keep();
                Ok(adopted)
            }
            Err(NotAdopted::Refused(problem)) => {
                made.file.keep();
                Err(problem)
            }
            Err(NotAdopted::Unusable(problem)) => Err(problem),
        }
    }

    fn update(&self, id: &str, change: impl FnOnce(&mut GenerateJob)) {
        self.jobs.update(|jobs| {
            if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                change(job);
            }
        });
    }
}

/// Asks the generators without holding up the thread that answers.
pub(crate) fn ask<T, F>(
    core: &Arc<Core>,
    work: impl FnOnce(Arc<Generators>) -> F + Send + 'static,
) -> Answer<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T, GenerateError>> + Send + 'static,
{
    let working = core
        .runtime
        .spawn(work(Arc::clone(&core.making.generators)));
    Box::pin(async move {
        let done = working.await.map_err(|_| refusals::closing())?;
        done.map_err(refusals::of_generate)
    })
}

/// Answers with the job as soon as it runs.
pub(crate) fn start(core: &Arc<Core>, request: GenerateRequest) -> Answer<GenerateStarted> {
    let making = Arc::clone(&core.making);
    let beginning = core.runtime.spawn(making.begin(request));
    Box::pin(async move { beginning.await.map_err(|_| refusals::closing())? })
}

fn fields_of(request: &GenerateRequest) -> Map<String, Value> {
    match serde_json::to_value(request) {
        Ok(Value::Object(fields)) => fields,
        _ => Map::new(),
    }
}

fn waiting(plan: &Plan, destination: &Destination, place: Option<f64>) -> GenerateJob {
    GenerateJob {
        id: Uuid::new_v4().to_string(),
        project_dir: destination.opening.folder.display().to_string(),
        generator: plan.generator.clone(),
        kind: plan.kind,
        prompt: plan.prompt.clone(),
        size: plan.size.clone(),
        seconds: plan.seconds,
        options: (!plan.options.is_empty()).then(|| plan.options.clone()),
        phase: GeneratePhase::Running,
        status: Some("Starting…".into()),
        started_at: iso_now(),
        estimate: Some(plan.estimate),
        error: None,
        media_id: None,
        name: None,
        place_at: place,
        placed: None,
    }
}

/// Puts the finished jobs behind those that still run, and forgets the oldest of them.
fn add(jobs: &mut Vec<GenerateJob>, job: GenerateJob) {
    let runs =
        |job: &GenerateJob| matches!(job.phase, GeneratePhase::Running | GeneratePhase::Importing);
    let (mut kept, finished): (Vec<_>, Vec<_>) = jobs.drain(..).partition(runs);
    let forgotten = finished.len().saturating_sub(FINISHED_KEPT);
    kept.extend(finished.into_iter().skip(forgotten));
    kept.push(job);
    *jobs = kept;
}

fn take_of(kind: GenerateKind) -> TakeKind {
    match kind {
        GenerateKind::Audio => TakeKind::Voiceover,
        GenerateKind::Image | GenerateKind::Video => TakeKind::Video,
    }
}

/// How the media was made, for the project's file.
fn source_of(plan: &Plan, made: &Made) -> Value {
    let mut source = json!({
        "module": plan.generator,
        "prompt": plan.prompt,
        "model": made.model,
        "kind": plan.kind,
    });
    if let Some(size) = plan.size.as_ref().filter(|size| !size.is_empty()) {
        source["size"] = size.as_str().into();
    }
    if let Some(seconds) = plan.seconds {
        source["seconds"] = uncut_compat::json::number(seconds);
    }
    if !plan.options.is_empty() {
        source["options"] = json!(plan.options);
    }
    source
}
