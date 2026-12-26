use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::Value;
use uncut_model::{Media, Project};
use uncut_protocol::{ProjectSnapshot, Refusal};
use uncut_store::session::{Edit, EditingSession, Snapshot};
use uncut_store::{NewProject, OpenProject, ProjectError, Projects};

use super::hub::Hub;
use super::project_thread::ProjectThread;
use super::watch::{FileState, Watcher};
use crate::refusals;

/// What everyone may read of the open project without asking its thread.
#[derive(Debug)]
pub(crate) struct Shown {
    pub snapshots: Arc<Hub<Option<ProjectSnapshot>>>,
    open: Mutex<Option<ShownProject>>,
}

#[derive(Clone, Debug)]
pub(crate) struct ShownProject {
    pub opening: u64,
    pub folder: PathBuf,
    pub revision: i64,
    pub project: Arc<Project>,
    /// Every media this opening has listed. Undo takes media out while a player may still read it.
    media: HashMap<String, Arc<Media>>,
}

/// The project thread's own: the open project and where projects are kept.
pub(crate) struct Desk {
    projects: Projects,
    shown: Arc<Shown>,
    thread: ProjectThread,
    open: Option<Opening>,
    openings: u64,
}

struct Opening {
    id: u64,
    session: EditingSession,
    file_problem: Option<String>,
    _watcher: Option<Watcher>,
}

/// Names an opening of a project. Work that outlasts it is refused.
#[derive(Clone, Debug)]
pub(crate) struct OpeningId {
    id: u64,
    pub folder: PathBuf,
}

impl Shown {
    pub fn new(snapshots: Arc<Hub<Option<ProjectSnapshot>>>) -> Self {
        Self {
            snapshots,
            open: Mutex::default(),
        }
    }

    pub fn project(&self) -> Option<ShownProject> {
        self.open().clone()
    }

    /// The file of a media that the open project lists, or listed since it was opened.
    pub fn media_file(&self, id: &str) -> Option<PathBuf> {
        let open = self.open();
        let open = open.as_ref()?;
        let media = open.media.get(id)?;
        Some(open.folder.join(&media.path))
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.open().as_ref().map(|open| open.folder.clone())
    }

    fn open(&self) -> MutexGuard<'_, Option<ShownProject>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn show(&self, opening: &Opening) {
        let project = opening.session.project();
        let mut open = self.open();
        let mut media = open
            .take()
            .filter(|open| open.opening == opening.id)
            .map(|open| open.media)
            .unwrap_or_default();
        let now = project.media.iter();
        media.extend(now.map(|media| (media.id.clone(), Arc::clone(media))));
        *open = Some(ShownProject {
            opening: opening.id,
            folder: opening.session.storage().folder().to_path_buf(),
            revision: opening.session.revision(),
            project: Arc::clone(project),
            media,
        });
    }
}

impl Opening {
    fn snapshot(&self) -> ProjectSnapshot {
        let now = self.session.snapshot();
        ProjectSnapshot {
            dir: self.session.storage().folder().display().to_string(),
            project: now.project,
            revision: now.revision.try_into().unwrap_or_default(),
            can_undo: now.can_undo,
            can_redo: now.can_redo,
            undo_stop: now.undo_stop.map(str::to_string),
            history_problem: now.history_problem,
            file_problem: self.file_problem.clone(),
        }
    }
}

impl Desk {
    pub fn new(projects: Projects, shown: Arc<Shown>, thread: ProjectThread) -> Self {
        Self {
            projects,
            shown,
            thread,
            open: None,
            openings: 0,
        }
    }

    pub fn projects(&self) -> &Projects {
        &self.projects
    }

    pub fn create(&mut self, new: &NewProject) -> Result<ProjectSnapshot, Refusal> {
        let open = self.projects.create(new).map_err(refusals::of_project)?;
        Ok(self.begin(EditingSession::new(open)))
    }

    /// The project that is open stays open when this one is refused.
    pub fn open(&mut self, folder: &Path) -> Result<ProjectSnapshot, Refusal> {
        let session = match self.take_if_open(folder) {
            Some(again) => again.map_err(refusals::of_project)?,
            None => self.projects.open(folder).map_err(refusals::of_project)?,
        };
        Ok(self.begin(EditingSession::new(session)))
    }

    fn take_if_open(&mut self, folder: &Path) -> Option<Result<OpenProject, ProjectError>> {
        let storage = self.open.as_mut()?.session.storage_mut();
        if !folder.is_absolute() || folder.canonicalize().ok()? != storage.folder() {
            return None;
        }
        if let Err(error) = storage.reopen() {
            return Some(Err(error));
        }
        self.open.take().map(|open| Ok(open.session.close()))
    }

    fn begin(&mut self, session: EditingSession) -> ProjectSnapshot {
        self.openings += 1;
        let id = self.openings;
        let folder = session.storage().folder().to_path_buf();
        let thread = self.thread.clone();
        let watcher = Watcher::start(&folder, move |is_final| {
            thread.ask_and_wait(move |desk| desk.check_file(id, is_final))
        });
        let opening = Opening {
            id,
            session,
            file_problem: None,
            _watcher: watcher
                .inspect_err(|error| {
                    tracing::warn!("changes to project.json from outside won't show: {error}");
                })
                .ok(),
        };
        let opening = self.open.insert(opening);
        publish(&self.shown, opening)
    }

    pub fn close(&mut self) {
        self.open = None;
        *self.shown.open() = None;
        self.shown.snapshots.set(None);
    }

    pub fn snapshot(&mut self) -> Result<ProjectSnapshot, Refusal> {
        opened(&mut self.open).map(|open| open.snapshot())
    }

    pub fn opening(&self) -> Option<OpeningId> {
        self.open.as_ref().map(|open| OpeningId {
            id: open.id,
            folder: open.session.storage().folder().to_path_buf(),
        })
    }

    pub fn edit(&mut self, edit: &Edit) -> Result<ProjectSnapshot, Refusal> {
        let open = opened(&mut self.open)?;
        open.session.edit(edit).map_err(refusals::of_session)?;
        Ok(publish(&self.shown, open))
    }

    /// Edits the project if it is still the same opening. Nothing happens without ops.
    pub fn edit_in(
        &mut self,
        opening: &OpeningId,
        plan: impl FnOnce(&Arc<Project>, &Path) -> (Vec<Value>, String),
    ) -> Result<(), Refusal> {
        let open = self.open.as_ref().filter(|open| open.id == opening.id);
        let open = open.ok_or_else(refusals::project_was_closed)?;
        let (ops, summary) = plan(open.session.project(), &opening.folder);
        if ops.is_empty() {
            return Ok(());
        }
        let edit = Edit {
            summary: Some(summary),
            ..Edit::new(Value::Array(ops))
        };
        self.edit(&edit).map(drop)
    }

    /// Works on the project if it is still the same opening, and shows what changed. False when it
    /// isn't.
    pub fn work_in(&mut self, opening: u64, work: impl FnOnce(&mut EditingSession)) -> bool {
        let Some(open) = self.open.as_mut().filter(|open| open.id == opening) else {
            return false;
        };
        let before = open.session.revision();
        work(&mut open.session);
        if open.session.revision() != before {
            publish(&self.shown, open);
        }
        true
    }

    pub fn undo(&mut self) -> Result<ProjectSnapshot, Refusal> {
        self.step(EditingSession::undo)
    }

    pub fn redo(&mut self) -> Result<ProjectSnapshot, Refusal> {
        self.step(EditingSession::redo)
    }

    fn step(
        &mut self,
        step: impl FnOnce(&mut EditingSession) -> Result<Snapshot, ProjectError>,
    ) -> Result<ProjectSnapshot, Refusal> {
        let open = opened(&mut self.open)?;
        let before = open.session.revision();
        step(&mut open.session).map_err(refusals::of_project)?;
        if open.session.revision() == before {
            return Ok(open.snapshot());
        }
        Ok(publish(&self.shown, open))
    }

    /// Loads `project.json` when something outside Uncut has changed it. A file that can't be
    /// loaded is told only when `is_final`: it may be half written.
    fn check_file(&mut self, opening: u64, is_final: bool) -> FileState {
        let Some(open) = self.open.as_mut().filter(|open| open.id == opening) else {
            return FileState::Settled;
        };
        let revision = open.session.revision();
        let problem = match reload_if_changed(&mut open.session) {
            Ok(()) => None,
            Err(_) if !is_final => return FileState::Unusable,
            Err(error) => Some(describe_unusable(&error)),
        };
        let is_news = open.session.revision() != revision || problem != open.file_problem;
        open.file_problem = problem;
        if is_news {
            publish(&self.shown, open);
        }
        FileState::Settled
    }
}

fn opened(open: &mut Option<Opening>) -> Result<&mut Opening, Refusal> {
    open.as_mut().ok_or_else(refusals::no_project)
}

fn reload_if_changed(session: &mut EditingSession) -> Result<(), ProjectError> {
    if session.storage().is_changed_on_disk() {
        session.reload()?;
    }
    Ok(())
}

fn describe_unusable(error: &ProjectError) -> String {
    let first = error.details.first();
    let first = first.map(|problem| format!(" ({} {})", problem.path, problem.message));
    format!(
        "project.json was changed outside Uncut and can't be loaded: {}{}. Uncut keeps the last \
         version that worked, and can't save until the file is a project again.",
        error.message,
        first.unwrap_or_default()
    )
}

fn publish(shown: &Shown, open: &Opening) -> ProjectSnapshot {
    shown.show(open);
    let snapshot = open.snapshot();
    shown.snapshots.set(Some(snapshot.clone()));
    snapshot
}
