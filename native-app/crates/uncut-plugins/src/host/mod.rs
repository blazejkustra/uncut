//! Runs the plugins' programs: started by the first call, started again after a crash, stopped
//! when they don't answer, and gone with Uncut.

mod command;
mod guard;
mod process;
mod result;

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uncut_compat::json::Object;

pub use command::Surroundings;
pub use guard::Guard;
pub use process::{LONGEST_LINE, Spec};
pub use result::{CAPTURES, Content, MOST_PICTURE_BYTES, PluginResult, context};

use process::{CANCELLED, Failure, Process};

const CRASH_WINDOW: Duration = Duration::from_secs(60);
/// After this many in that time a plugin isn't started for a while.
const MOST_CRASHES: usize = 5;
const SHORTEST_WAIT: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(8);

/// How far a call has come.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub done: f64,
    pub total: Option<f64>,
    pub message: Option<String>,
}

pub type Progress = Arc<dyn Fn(Step) + Send + Sync>;

type Answering = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

/// Answers what a plugin asks of Uncut: the plugin's id, the method, its parameters. None for a
/// method that there isn't.
pub type Requests = Arc<dyn Fn(&str, &str, Value) -> Option<Answering> + Send + Sync>;

/// One call of a plugin's tool.
#[derive(Clone, Default)]
pub struct Call {
    pub tool: String,
    pub arguments: Value,
    /// What Uncut tells the plugin beside the arguments.
    pub context: Object,
    /// Instead of the plugin's own.
    pub timeout: Option<Duration>,
    pub cancel: CancellationToken,
    pub progress: Option<Progress>,
}

/// Asked before each start.
pub(crate) type Around =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Surroundings> + Send>> + Send + Sync>;

/// Why a plugin may not be called right now, asked again and again.
pub type Allowed = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub struct Host {
    around: Around,
    requests: OnceLock<Requests>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
}

struct Slot {
    spec: Spec,
    /// Held while the program starts, so that everyone waits for the one start.
    running: tokio::sync::Mutex<Option<Arc<Process>>>,
    /// The same program for those who may not wait.
    process: Mutex<Option<Arc<Process>>>,
    crashes: Mutex<Vec<Instant>>,
    is_over: CancellationToken,
}

impl Host {
    pub(crate) fn new(around: Around) -> Self {
        Self {
            around,
            requests: OnceLock::new(),
            slots: Mutex::default(),
        }
    }

    /// Who answers the plugins' own requests, from the next start on. Set once.
    pub fn serve(&self, requests: Requests) {
        if self.requests.set(requests).is_err() {
            tracing::warn!("someone answers the plugins' requests already");
        }
    }

    /// The process groups that run, by plugin.
    pub fn running(&self) -> Vec<(String, i32)> {
        let slots = self.slots();
        let running = slots.iter().filter_map(|(id, slot)| {
            let process = lock(&slot.process).clone()?;
            process.is_alive().then(|| (id.clone(), process.number()))
        });
        running.collect()
    }

    /// Never fails: what goes wrong is an answer that the agent can read. `allowed` is asked once
    /// more when the program is up, since the user may have taken the approval back meanwhile.
    pub async fn call(&self, spec: &Spec, call: Call, allowed: Allowed) -> PluginResult {
        let slot = self.slot(spec).await;
        let started = tokio::select! {
            started = slot.running_process(&self.around, self.requests.get()) => started,
            () = call.cancel.cancelled() => return PluginResult::error(CANCELLED),
        };
        if let Some(refusal) = allowed() {
            return PluginResult::error(refusal);
        }
        let process = match started {
            Ok(process) => process,
            Err(reason) => return PluginResult::error(reason),
        };
        let mut parameters = json!({ "name": call.tool, "arguments": call.arguments });
        if parameters["arguments"].is_null() {
            parameters["arguments"] = json!({});
        }
        if !call.context.is_empty() {
            parameters["_meta"] = call.context.into();
        }
        let longest = call.timeout.unwrap_or(spec.timeout);
        let answer = process
            .request(
                "tools/call",
                parameters,
                longest,
                Some(&call.cancel),
                call.progress,
            )
            .await;
        match answer {
            Ok(answer) => PluginResult::read(&answer),
            Err(Failure::Cancelled) => PluginResult::error(CANCELLED),
            Err(Failure::TimedOut(reason)) => {
                process.kill();
                PluginResult::error(format!(
                    "{reason}, so Uncut stopped it. It starts again on the next call."
                ))
            }
            Err(Failure::Said(reason)) => {
                let again = if process.is_alive() {
                    ""
                } else {
                    " It starts again on the next call."
                };
                PluginResult::error(format!("{reason}.{again}"))
            }
        }
    }

    async fn slot(&self, spec: &Spec) -> Arc<Slot> {
        let replaced = {
            let mut slots = self.slots();
            match slots.get(&spec.id) {
                Some(slot) if slot.spec.starts_the_same(spec) => return Arc::clone(slot),
                _ => slots.insert(spec.id.clone(), Arc::new(Slot::new(spec.clone()))),
            }
        };
        if let Some(replaced) = replaced {
            replaced.stop().await;
        }
        let mut slots = self.slots();
        let slot = slots
            .entry(spec.id.clone())
            .or_insert_with(|| Arc::new(Slot::new(spec.clone())));
        Arc::clone(slot)
    }

    pub async fn stop(&self, id: &str) {
        let slot = self.slots().remove(id);
        if let Some(slot) = slot {
            slot.stop().await;
        }
    }

    /// Stops every plugin but these, started like this.
    pub async fn retain(&self, keep: &HashMap<String, Spec>) {
        let is_kept = |id: &str, slot: &Slot| {
            let spec = keep.get(id);
            spec.is_some_and(|spec| spec.starts_the_same(&slot.spec))
        };
        let gone = {
            let slots = self.slots();
            let gone = slots.iter().filter(|(id, slot)| !is_kept(id, slot));
            gone.map(|(id, _)| id.clone()).collect()
        };
        self.stop_these(gone).await;
    }

    pub async fn stop_all(&self) {
        let all = self.slots().keys().cloned().collect();
        self.stop_these(all).await;
    }

    async fn stop_these(&self, ids: Vec<String>) {
        let stopped: Vec<_> = {
            let mut slots = self.slots();
            ids.iter().filter_map(|id| slots.remove(id)).collect()
        };
        let stopping = stopped
            .into_iter()
            .map(|slot| tokio::spawn(async move { slot.stop().await }));
        for stopping in stopping.collect::<Vec<_>>() {
            let _ = stopping.await;
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Arc<Slot>>> {
        lock(&self.slots)
    }
}

impl Slot {
    fn new(spec: Spec) -> Self {
        Self {
            spec,
            running: tokio::sync::Mutex::default(),
            process: Mutex::default(),
            crashes: Mutex::default(),
            is_over: CancellationToken::new(),
        }
    }

    /// The start goes on when the caller goes away: others may wait for it.
    async fn running_process(
        self: &Arc<Self>,
        around: &Around,
        requests: Option<&Requests>,
    ) -> Result<Arc<Process>, String> {
        if let Some(process) = lock(&self.process).clone()
            && process.is_alive()
        {
            return Ok(process);
        }
        let (slot, around, requests) = (Arc::clone(self), Arc::clone(around), requests.cloned());
        let starting = tokio::spawn(async move { slot.start(around, requests).await });
        starting.await.unwrap_or_else(|_| Err(self.was_stopped()))
    }

    async fn start(
        self: Arc<Self>,
        around: Around,
        requests: Option<Requests>,
    ) -> Result<Arc<Process>, String> {
        let mut running = self.running.lock().await;
        if let Some(process) = running.as_ref().filter(|process| process.is_alive()) {
            return Ok(Arc::clone(process));
        }
        let wait = self.wait_after_crashes()?;
        let start = async {
            let around = around().await;
            tokio::time::sleep(wait).await;
            Process::start(&self.spec, &around, requests).await
        };
        let started = tokio::select! {
            started = start => started,
            () = self.is_over.cancelled() => return Err(self.was_stopped()),
        };
        match started {
            Ok(process) => {
                let process = Arc::new(process);
                *lock(&self.process) = Some(Arc::clone(&process));
                *running = Some(Arc::clone(&process));
                tokio::spawn(Arc::clone(&self).count_crash(Arc::downgrade(&process)));
                Ok(process)
            }
            Err(reason) => {
                lock(&self.crashes).push(Instant::now());
                Err(reason)
            }
        }
    }

    async fn count_crash(self: Arc<Self>, process: std::sync::Weak<Process>) {
        if let Some(process) = process.upgrade() {
            process.ended().await;
            if !process.was_stopped_by_us() {
                lock(&self.crashes).push(Instant::now());
            }
        }
    }

    fn was_stopped(&self) -> String {
        format!("{} was stopped.", self.spec.name)
    }

    fn wait_after_crashes(&self) -> Result<Duration, String> {
        let mut crashes = lock(&self.crashes);
        crashes.retain(|crash| crash.elapsed() < CRASH_WINDOW);
        let Some(last) = crashes.last() else {
            return Ok(Duration::ZERO);
        };
        if crashes.len() >= MOST_CRASHES {
            return Err(format!(
                "{} stopped unexpectedly {} times in the last minute, so Uncut isn't starting it \
                 again for now. Try again in a minute.",
                self.spec.name,
                crashes.len()
            ));
        }
        let doublings = crashes.len() as u32 - 1;
        let wait = LONGEST_WAIT.min(SHORTEST_WAIT * 2_u32.pow(doublings));
        Ok(wait.saturating_sub(last.elapsed()))
    }

    async fn stop(&self) {
        self.is_over.cancel();
        let process = self.running.lock().await.take();
        lock(&self.process).take();
        if let Some(process) = process {
            process.stop().await;
        }
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}
