use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread::{self, JoinHandle};

use tokio::sync::oneshot;
use uncut_protocol::{Answer, Refusal};
use uncut_store::Projects;

use super::desk::{Desk, Shown};
use crate::refusals;

/// Past this, new work is refused as busy.
const MOST_WAITING: usize = 256;

/// The one thread that changes the open project. Work is done in the order it was asked. What still
/// waits when it ends is dropped with this channel, and so refused; a bounded one of crossbeam
/// would keep it.
#[derive(Clone)]
pub(crate) struct ProjectThread(SyncSender<Message>);

type Work = Box<dyn FnOnce(&mut Desk) + Send>;

enum Message {
    Work(Work),
    Stop,
}

impl ProjectThread {
    pub fn start(projects: Projects, shown: Arc<Shown>) -> io::Result<(Self, JoinHandle<()>)> {
        let (sender, waiting) = sync_channel(MOST_WAITING);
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
        let (tell, answer) = sync_channel(1);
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use uncut_model::Modules;
    use uncut_store::Recents;

    use super::*;
    use crate::service::{Hub, Order};

    #[test]
    fn work_that_waits_when_it_stops_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let recents = Recents::in_folder(folder.path());
        let projects = Projects::new(Arc::new(Modules::default()), recents);
        let order = Arc::<Order>::default();
        let shown = Shown::new(Hub::new(&order, None), Hub::new(&order, None));
        let (project, thread) = ProjectThread::start(projects, Arc::new(shown)).unwrap();

        let (go, may_go) = channel::<()>();
        drop(project.ask(move |_| Ok(may_go.recv().is_ok())));
        project.stop();
        let (tell, told) = channel();
        let asking = project.clone();
        thread::spawn(move || tell.send(asking.ask_and_wait(|_| ())));
        thread::sleep(Duration::from_millis(50));
        go.send(()).unwrap();
        assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(None));
        thread.join().unwrap();
    }
}
