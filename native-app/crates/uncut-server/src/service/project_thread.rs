use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use tokio::sync::oneshot;
use uncut_protocol::{Answer, Refusal};
use uncut_store::Projects;

use super::desk::{Desk, Shown};
use crate::refusals;

/// Past this, new work is refused as busy.
const MOST_WAITING: usize = 256;

/// The one thread that changes the open project. Work is done in the order it was asked.
#[derive(Clone)]
pub(crate) struct ProjectThread(Sender<Message>);

type Work = Box<dyn FnOnce(&mut Desk) + Send>;

enum Message {
    Work(Work),
    Stop,
}

impl ProjectThread {
    pub fn start(projects: Projects, shown: Arc<Shown>) -> io::Result<(Self, JoinHandle<()>)> {
        let (sender, waiting) = bounded(MOST_WAITING);
        let handle = Self(sender);
        let desk = Desk::new(projects, shown, handle.clone());
        let thread = thread::Builder::new()
            .name("uncut-project".to_string())
            .spawn(move || run(desk, &waiting))?;
        Ok((handle, thread))
    }

    /// Asks at once, so that answers awaited later still keep their order.
    pub fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Desk) -> Result<T, Refusal> + Send + 'static,
    ) -> Answer<T> {
        let (tell, answer) = oneshot::channel();
        let work = guarded(work, move |result| {
            let _ = tell.send(result);
        });
        let refused = match self.0.try_send(Message::Work(work)) {
            Ok(()) => None,
            Err(TrySendError::Full(_)) => Some(refusals::busy()),
            Err(TrySendError::Disconnected(_)) => Some(refusals::closing()),
        };
        Box::pin(async move {
            match refused {
                Some(refusal) => Err(refusal),
                None => answer.await.unwrap_or_else(|_| Err(refusals::closing())),
            }
        })
    }

    /// For threads of our own that may wait. Nothing when the service has stopped.
    pub fn ask_and_wait<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Desk) -> T + Send + 'static,
    ) -> Option<T> {
        let (tell, answer) = bounded(1);
        let work = guarded(
            |desk| Ok(work(desk)),
            move |result: Result<T, Refusal>| {
                let _ = tell.send(result.ok());
            },
        );
        self.0.send(Message::Work(work)).ok()?;
        answer.recv().ok().flatten()
    }

    /// Closes the project after the work that already waits.
    pub fn stop(&self) {
        let _ = self.0.send(Message::Stop);
    }
}

/// Work that fails with a panic closes the project and leaves the service running.
fn guarded<T>(
    work: impl FnOnce(&mut Desk) -> Result<T, Refusal> + Send + 'static,
    tell: impl FnOnce(Result<T, Refusal>) + Send + 'static,
) -> Work {
    Box::new(move |desk| {
        let result = catch_unwind(AssertUnwindSafe(|| work(desk)));
        tell(result.unwrap_or_else(|_| {
            tracing::error!("the project was closed: work on it panicked");
            desk.close();
            Err(refusals::stopped())
        }));
    })
}

fn run(mut desk: Desk, waiting: &Receiver<Message>) {
    for message in waiting {
        match message {
            Message::Work(work) => work(&mut desk),
            Message::Stop => break,
        }
    }
    desk.close();
}
