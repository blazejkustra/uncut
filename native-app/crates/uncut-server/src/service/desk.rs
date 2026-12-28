use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use uncut_core::plan::{NewSize, resize_copy};
use uncut_engine::Outlines;
use uncut_media::Cancel;
use uncut_model::{JsonField, Media, Project};
use uncut_protocol::{
    BrokenProject, GoodVersion, HistoryState, PastProject, ProjectSnapshot, Refusal,
};
use uncut_store::session::{AgentEdit, Edit, EditingSession, SessionError, Snapshot};
use uncut_store::{CopyFormat, NewProject, OpenProject, ProjectError, Projects, Reason};

use super::history;
use super::hub::Hub;
use super::project_thread::ProjectThread;
use super::watch::{FileState, Watcher};
use crate::refusals;

/// What everyone may read of the open project without asking its thread.
#[derive(Debug)]
pub(crate) struct Shown {
    pub snapshots: Arc<Hub<Option<ProjectSnapshot>>>,
    pub history: Arc<Hub<Option<HistoryState>>>,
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
    /// Stops what is made of its media when it closes.
    work: Cancel,
}

/// A media of the open project, with what is needed to make something of it.
#[derive(Clone, Debug)]
pub(crate) struct ShownMedia {
    pub folder: PathBuf,
    pub media: Arc<Media>,
    /// Ends with the project.
    pub work: Cancel,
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
    pub fn new(
        snapshots: Arc<Hub<Option<ProjectSnapshot>>>,
        history: Arc<Hub<Option<HistoryState>>>,
    ) -> Self {
        Self {
            snapshots,
            history,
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

    pub fn media(&self, id: &str) -> Option<ShownMedia> {
        let open = self.open();
        let open = open.as_ref()?;
        Some(ShownMedia {
            folder: open.folder.clone(),
            media: Arc::clone(open.media.get(id)?),
            work: open.work.clone(),
        })
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.open().as_ref().map(|open| open.folder.clone())
    }

    fn hide(&self) {
        if let Some(open) = self.open().take() {
            open.work.cancel();
        }
    }

    fn open(&self) -> MutexGuard<'_, Option<ShownProject>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn show(&self, opening: &Opening) {
        let project = opening.session.project();
        let mut open = self.open();
        let before = open.take();
        let (mut media, work) = match before {
            Some(before) if before.opening == opening.id => (before.media, before.work),
            before => {
                if let Some(before) = before {
                    before.work.cancel();
                }
                Default::default()
            }
        };
        let now = project.media.iter();
        media.extend(now.map(|media| (media.id.clone(), Arc::clone(media))));
        *open = Some(ShownProject {
            opening: opening.id,
            folder: opening.session.storage().folder().to_path_buf(),
            revision: opening.session.revision(),
            project: Arc::clone(project),
            media,
            work,
        });
    }
}

impl Opening {
    fn folder(&self) -> &Path {
        self.session.storage().folder()
    }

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

    /// Copies the open project for another shape and opens the copy in its place.
    pub fn copy(&mut self, format: &CopyFormat) -> Result<ProjectSnapshot, Refusal> {
        let open = opened(&mut self.open)?;
        let copy = self.projects.copy(open.session.storage(), format);
        Ok(self.begin(EditingSession::new(copy.map_err(refusals::of_project)?)))
    }

    /// The same beside the open project, which stays open, with everything fitted to the shape.
    pub fn copy_beside(
        &mut self,
        opening: u64,
        label: String,
        size: NewSize,
    ) -> Result<PathBuf, Refusal> {
        let open = self.open.as_ref().filter(|open| open.id == opening);
        let open = open.ok_or_else(refusals::project_was_closed)?;
        let format = CopyFormat {
            label,
            width: size.width,
            height: size.height,
        };
        let copy = self.projects.copy(open.session.storage(), &format);
        let mut copy = EditingSession::new(copy.map_err(refusals::of_project)?);
        let folder = copy.storage().folder().to_path_buf();
        let plan = resize_copy(copy.project(), size, &mut Outlines::default());
        let edit = Edit {
            summary: Some(plan.summary),
            ..Edit::new(plan.ops.iter().map(JsonField::to_value).collect())
        };
        if let Err(error) = copy.edit(&edit) {
            drop(copy);
            self.projects.recents().forget(&folder);
            let _ = fs::remove_dir_all(&folder);
            return Err(refusals::of_session(error));
        }
        Ok(folder)
    }

    /// Renames a project whether or not it is open.
    pub fn rename(&mut self, folder: &Path, name: &str) -> Result<(), Refusal> {
        let edit = rename(name);
        if self.is_open_at(folder) {
            return self.edit(&edit).map(drop);
        }
        let project = self.projects.open(folder).map_err(refusals::of_project)?;
        let mut session = EditingSession::new(project);
        session.edit(&edit).map_err(refusals::of_session)?;
        Ok(())
    }

    /// Reads `project.json` again. One that can't be used is refused, and the project stays.
    pub fn reload(&mut self) -> Result<ProjectSnapshot, Refusal> {
        let open = opened(&mut self.open)?;
        open.session.reload().map_err(refusals::of_project)?;
        open.file_problem = None;
        Ok(publish(&self.shown, open))
    }

    /// Why the file of a project can't be used. Nothing when it can.
    pub fn broken(&self, folder: &Path) -> Result<Option<BrokenProject>, Refusal> {
        let broken = self.projects.broken(folder).map_err(refusals::of_project)?;
        Ok(broken.map(|broken| BrokenProject {
            why: broken.why,
            last_good: broken.last_good.map(|row| GoodVersion {
                at: row.at,
                label: row.label,
            }),
        }))
    }

    /// The version that is open is the last good one of an open project.
    pub fn open_last_good(&mut self, folder: &Path) -> Result<ProjectSnapshot, Refusal> {
        if self.is_open_at(folder) {
            let open = opened(&mut self.open)?;
            let replaced = open.session.storage_mut().replace_broken_file();
            replaced.map_err(refusals::of_project)?;
            return self.reload();
        }
        let open = self.projects.open_last_good(folder);
        Ok(self.begin(EditingSession::new(open.map_err(refusals::of_project)?)))
    }

    fn is_open_at(&self, folder: &Path) -> bool {
        let is_folder = |open: &Opening| folder.canonicalize().is_ok_and(|it| it == open.folder());
        self.open.as_ref().is_some_and(is_folder)
    }

    pub fn project_at(&mut self, revision: u64) -> Result<PastProject, Refusal> {
        let open = opened(&mut self.open)?;
        let past = open.session.project_at(history::stored(revision));
        let project = past.map_err(refusals::of_project)?;
        Ok(PastProject { revision, project })
    }

    pub fn go_back_to(&mut self, revision: u64) -> Result<ProjectSnapshot, Refusal> {
        self.step(|session| session.go_back_to(history::stored(revision)))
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
        self.shown.hide();
        self.shown.snapshots.set(None);
        self.shown.history.set(None);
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

    /// Edits the project if it is still the same opening, for the user or as a part of an agent's
    /// turn. Gives the revision and the project after it. Nothing happens without ops.
    pub fn edit_in(
        &mut self,
        opening: &OpeningId,
        turn: Option<&str>,
        plan: impl FnOnce(&Arc<Project>, &Path) -> (Vec<Value>, String),
    ) -> Result<Option<(i64, Arc<Project>)>, Refusal> {
        let open = self.open.as_ref().filter(|open| open.id == opening.id);
        let open = open.ok_or_else(refusals::project_was_closed)?;
        let (ops, summary) = plan(open.session.project(), &opening.folder);
        if ops.is_empty() {
            return Ok(None);
        }
        let edit = Edit {
            summary: Some(summary),
            agent: turn.map(AgentEdit::new),
            ..Edit::new(Value::Array(ops))
        };
        self.edit(&edit)?;
        let session = self.open.as_ref().map(|open| &open.session);
        Ok(session.map(|session| (session.revision(), Arc::clone(session.project()))))
    }

    /// The open project, when it is still the opening with this number.
    pub fn opening_of(&self, opening: u64) -> Option<OpeningId> {
        self.opening().filter(|open| open.id == opening)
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
        self.step(|session| Ok(session.undo()?))
    }

    pub fn redo(&mut self) -> Result<ProjectSnapshot, Refusal> {
        self.step(|session| Ok(session.redo()?))
    }

    fn step(
        &mut self,
        step: impl FnOnce(&mut EditingSession) -> Result<Snapshot, SessionError>,
    ) -> Result<ProjectSnapshot, Refusal> {
        let open = opened(&mut self.open)?;
        let before = open.session.revision();
        step(&mut open.session).map_err(refusals::of_session)?;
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

fn rename(name: &str) -> Edit {
    Edit {
        summary: Some("Rename project".to_string()),
        ..Edit::new(json!([{ "op": "update_project", "set": { "name": name } }]))
    }
}

fn reload_if_changed(session: &mut EditingSession) -> Result<(), ProjectError> {
    if session.storage().is_changed_on_disk() {
        session.reload()?;
    }
    Ok(())
}

fn describe_unusable(error: &ProjectError) -> String {
    let why = match error.reason {
        Reason::Invalid => uncut_store::explain(error),
        Reason::Missing => "The project file isn't there any more.".to_string(),
        _ => format!("{}.", error.message),
    };
    format!(
        "Another app changed this project's file. {why} Uncut keeps the last version that worked, \
         and can't save until this is settled."
    )
}

fn publish(shown: &Shown, open: &Opening) -> ProjectSnapshot {
    shown.show(open);
    shown.history.set(Some(history::state_of(&open.session)));
    let snapshot = open.snapshot();
    shown.snapshots.set(Some(snapshot.clone()));
    snapshot
}
