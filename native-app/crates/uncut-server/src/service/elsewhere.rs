//! Projects that an agent works on without having them open. One that a window of this program has
//! open is borrowed from there, so that both have the same project. Another is opened for the
//! moment.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use uncut_model::is_same_folder;
use uncut_protocol::Refusal;
use uncut_store::Projects;
use uncut_store::session::EditingSession;

use super::desk::Opening;
use super::project_thread::ProjectThread;
use crate::refusals;

/// For a window that is just closing the project.
const TRIES: usize = 100;
const PAUSE: Duration = Duration::from_millis(20);
const PATIENCE: Duration = Duration::from_secs(20);

const MISSED: &str = "The copy was changed in another window";

struct Known {
    folder: PathBuf,
    thread: ProjectThread,
    is_open: Weak<()>,
}

/// The projects that the windows have open.
static OPEN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
/// Held while a project is opened: for the moment, or for good.
static OPENING: Mutex<()> = Mutex::new(());

fn known() -> MutexGuard<'static, Vec<Known>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Nobody opens a project for the moment until this is dropped.
pub(super) fn pause() -> MutexGuard<'static, ()> {
    OPENING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The project counts as open there for as long as what this gives is kept.
pub(super) fn note(folder: &Path, thread: &ProjectThread) -> Arc<()> {
    let kept = Arc::new(());
    let mut known = known();
    known.retain(|it| it.is_open.strong_count() > 0);
    known.push(Known {
        folder: folder.to_path_buf(),
        thread: thread.clone(),
        is_open: Arc::downgrade(&kept),
    });
    kept
}

fn thread_of(folder: &Path) -> Option<ProjectThread> {
    let known = known();
    let mut open = known.iter().filter(|it| it.is_open.strong_count() > 0);
    let found = open.find(|it| is_same_folder(&it.folder, folder))?;
    Some(found.thread.clone())
}

/// A project that agents of a window work on without having it open there.
pub(super) struct Beside {
    pub folder: PathBuf,
    /// The revision from which on they know all that happened.
    since: i64,
    left_at: Option<i64>,
    has_gap: bool,
}

impl Beside {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            since: 0,
            left_at: None,
            has_gap: false,
        }
    }

    fn arrive(&mut self, revision: i64) {
        if self.left_at != Some(revision) {
            self.has_gap = self.left_at.is_some();
            self.since = revision;
        }
    }

    /// Works on the project in a session that a window has.
    pub fn work_in<T>(
        &mut self,
        session: &mut EditingSession,
        work: impl FnOnce(&mut EditingSession) -> T,
    ) -> T {
        self.arrive(session.revision());
        let done = work(session);
        self.left_at = Some(session.revision());
        done
    }

    fn work_alone<T>(
        &mut self,
        mut session: EditingSession,
        work: impl FnOnce(&mut EditingSession) -> T,
    ) -> T {
        self.arrive(session.revision());
        session.resume(self.since, self.has_gap.then_some(MISSED));
        self.work_in(&mut session, work)
    }
}

pub(super) fn work_on<T>(
    projects: &Projects,
    project: &mut Beside,
    work: impl FnOnce(&mut EditingSession) -> T,
) -> Result<T, Refusal> {
    for _ in 0..TRIES {
        let quiet = pause();
        let Some(thread) = thread_of(&project.folder) else {
            let open = projects.open(&project.folder);
            let session = EditingSession::new(open.map_err(refusals::of_project)?);
            return Ok(project.work_alone(session, work));
        };
        drop(quiet);
        if let Some(mut loan) = borrow(&thread, &project.folder) {
            return Ok(project.work_in(loan.session(), work));
        }
        thread::sleep(PAUSE);
    }
    Err(refusals::busy_elsewhere())
}

fn borrow(thread: &ProjectThread, folder: &Path) -> Option<Loan> {
    let (lend, lent) = sync_channel(1);
    let folder = folder.to_path_buf();
    drop(thread.ask(move |desk| {
        desk.lend(&folder, &lend);
        Ok(())
    }));
    lent.recv_timeout(PATIENCE).ok()
}

/// Another window's project, which goes back when this is dropped.
pub(super) struct Loan {
    open: Option<Opening>,
    back: SyncSender<Opening>,
}

impl Loan {
    pub fn of(open: Opening) -> (Self, Receiver<Opening>) {
        let (back, returned) = sync_channel(1);
        let loan = Self {
            open: Some(open),
            back,
        };
        (loan, returned)
    }

    fn session(&mut self) -> &mut EditingSession {
        let open = self.open.as_mut();
        &mut open.expect("it is there until the loan is dropped").session
    }
}

impl Drop for Loan {
    fn drop(&mut self) {
        if let Some(open) = self.open.take() {
            let _ = self.back.send(open);
        }
    }
}
