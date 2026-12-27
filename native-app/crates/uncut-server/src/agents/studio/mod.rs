//! Draws, measures and tries out what agents ask for, on a thread of its own that is there only
//! while they do. The preview doesn't wait for it.

mod bench;
mod check;
mod elements;
mod frames;
mod logo;
mod measure;
mod one_clip;
mod pictures;
mod shader;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use tokio::sync::oneshot;
use uncut_agent::hosts::Edit;
use uncut_media::Cancel;
use uncut_protocol::{Answer, Refusal};

use self::bench::Bench;
pub(super) use self::check::{FromPlugins, Known, check, evidence};
pub(super) use self::shader::try_on_a_picture;
use super::client::LateClient;
use crate::copies::NoCopy;
use crate::refusals;

/// Longer than an agent usually thinks between two looks.
const IDLE: Duration = Duration::from_secs(20);
/// For the mattes and faces that a picture needs. Without them it is drawn as it is.
const TIME_TO_LOOK: Duration = Duration::from_secs(45);

type Job = Box<dyn FnOnce(&mut Bench) + Send>;

#[derive(Clone)]
pub(super) struct Studio(Arc<Inner>);

struct Inner {
    client: Arc<LateClient>,
    /// None while no thread waits for jobs.
    line: Mutex<Option<Sender<Job>>>,
}

/// Stops the work of an answer that nobody waits for any more.
struct StopsWhenDropped(Cancel);

impl Drop for StopsWhenDropped {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Studio {
    pub fn new(client: Arc<LateClient>) -> Self {
        Self(Arc::new(Inner {
            client,
            line: Mutex::default(),
        }))
    }

    /// Runs after the work asked before. An error is a sentence for the agent.
    pub fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Bench, &Cancel) -> Result<T, String> + Send + 'static,
    ) -> Answer<T> {
        let (done, answer) = oneshot::channel();
        let cancel = Cancel::default();
        let guard = StopsWhenDropped(cancel.clone());
        let job = move |bench: &mut Bench| {
            if !cancel.is_cancelled() {
                let _ = done.send(work(bench, &cancel));
            }
        };
        let sent = self.0.send(Box::new(job));
        Box::pin(async move {
            let _guard = guard;
            sent?;
            let done = answer.await.map_err(|_| broken())?;
            done.map_err(|why| Refusal::new("io", why))
        })
    }

    /// The same, once the backwards copies are there that the edit's pictures are read from.
    fn with_backwards<T: Send + 'static>(
        &self,
        edit: Edit,
        work: impl FnOnce(&mut Bench, &Cancel) -> Result<T, String> + Send + 'static,
    ) -> Answer<T> {
        let copies = match self.0.client.core() {
            Ok(core) => Arc::clone(&core.copies),
            Err(refusal) => return Box::pin(async { Err(refusal) }),
        };
        self.work(move |bench, cancel| {
            let Edit {
                folder, project, ..
            } = &edit;
            let ready = copies.ready_backwards(folder, project, cancel, &mut |_, _| {});
            let _pins = ready.map_err(|problem| match problem {
                NoCopy::Cancelled => "it was stopped".to_owned(),
                NoCopy::Failed(why) => why,
            })?;
            copies.wait_for_vision(TIME_TO_LOOK, cancel);
            work(bench, cancel)
        })
    }
}

impl Inner {
    fn send(self: &Arc<Self>, job: Job) -> Result<(), Refusal> {
        let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        let job = match line.as_ref() {
            Some(line) => match line.send(job) {
                Ok(()) => return Ok(()),
                Err(unsent) => unsent.into_inner(),
            },
            None => job,
        };
        let tools = self.client.core()?.exports.tools().clone();
        let (sender, jobs) = unbounded();
        let studio = Arc::clone(self);
        thread::Builder::new()
            .name("uncut-agent-studio".to_owned())
            .spawn(move || studio.run(Bench::new(tools), &jobs))
            .map_err(|_| refusals::busy())?;
        let _ = sender.send(job);
        *line = Some(sender);
        Ok(())
    }

    fn run(&self, mut bench: Bench, jobs: &Receiver<Job>) {
        while let Some(job) = self.next(jobs) {
            if catch_unwind(AssertUnwindSafe(|| job(&mut bench))).is_err() {
                bench.clear();
            }
        }
    }

    fn next(&self, jobs: &Receiver<Job>) -> Option<Job> {
        if let Ok(job) = jobs.recv_timeout(IDLE) {
            return Some(job);
        }
        let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        let late = jobs.try_recv().ok();
        if late.is_none() {
            *line = None;
        }
        late
    }
}

fn broken() -> Refusal {
    Refusal::new("io", "Uncut's renderer stopped after an error of its own.")
}
