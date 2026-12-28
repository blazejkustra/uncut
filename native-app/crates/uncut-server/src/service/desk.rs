use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use uncut_core::clip_box::Size;
use uncut_core::people::SeenInMedia;
use uncut_core::plan::{NewSize, keep_people, resize_copy};
use uncut_engine::Outlines;
use uncut_media::Cancel;
use uncut_model::{JsonField, Media, Project, is_same_folder};
use uncut_protocol::{
    BrokenProject, GoodVersion, HistoryState, PastProject, ProjectSnapshot, Refusal,
};
use uncut_store::session::{AgentEdit, Edit, EditingSession, SessionError, Snapshot};
use uncut_store::{CopyFormat, NewProject, OpenProject, ProjectError, Projects, Reason};

use super::elsewhere::{self, Beside, Loan};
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
    is_waiting: AtomicBool,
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
    /// The other projects that agents work on from here, by their number after `BESIDE`.
    beside: Vec<Beside>,
}

/// The openings from this one on are projects beside the open one.
const BESIDE: u64 = 1 << 32;

fn place_beside(opening: u64) -> Option<usize> {
    usize::try_from(opening.checked_sub(BESIDE)?).ok()
}

pub(super) struct Opening {
    id: u64,
    pub session: EditingSession,
    file_problem: Option<String>,
    _watcher: Option<Watcher>,
    _known: Arc<()>,
}

/// The open project right after its canvas got another size.
#[derive(Clone, Debug)]
pub(crate) struct Reshaped {
    pub opening: OpeningId,
    pub revision: i64,
    pub before: Size,
    pub now: Size,
}

/// Names an opening of a project. Work that outlasts it is refused.
#[derive(Clone, Debug)]
pub(crate) struct OpeningId {
    pub id: u64,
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
            is_waiting: AtomicBool::new(false),
        }
    }

    /// No project is open here, and none is about to be.
    pub fn is_empty(&self) -> bool {
        !self.is_waiting.load(Ordering::Relaxed) && self.open().is_none()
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
        let now = ShownProject::of(opening.id, &opening.session);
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
        media.extend(now.media);
        *open = Some(ShownProject { media, work, ..now });
    }
}

impl ShownProject {
    fn of(opening: u64, session: &EditingSession) -> Self {
        let project = session.project();
        let media = project.media.iter();
        Self {
            opening,
            folder: session.storage().folder().to_path_buf(),
            revision: session.revision(),
            project: Arc::clone(project),
            media: media
                .map(|media| (media.id.clone(), Arc::clone(media)))
                .collect(),
            work: Cancel::default(),
        }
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
            beside: Vec::new(),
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
        let _quiet = elsewhere::pause();
        let session = match self.take_if_open(folder) {
            Some(again) => again.map_err(refusals::of_project)?,
            None => self.wait_for(folder)?,
        };
        Ok(self.begin(EditingSession::new(session)))
    }

    /// Another program may take seconds to let go of the project.
    fn wait_for(&self, folder: &Path) -> Result<OpenProject, Refusal> {
        self.shown.is_waiting.store(true, Ordering::Relaxed);
        let opened = self.projects.open(folder);
        self.shown.is_waiting.store(false, Ordering::Relaxed);
        opened.map_err(refusals::of_project)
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
        let format = CopyFormat {
            label,
            width: size.width,
            height: size.height,
        };
        let projects = self.projects.clone();
        let copy = self.with_session(opening, |from| projects.copy(from.storage(), &format))?;
        let mut copy = EditingSession::new(copy.map_err(refusals::of_project)?);
        let folder = copy.storage().folder().to_path_buf();
        let plan = resize_copy(copy.project(), size, &mut Outlines::default());
        let edit = Edit {
            summary: Some(plan.summary),
            ..Edit::new(plan.ops.iter().map(JsonField::to_value).collect())
        };
        if let Err(error) = copy.edit(&edit) {
            drop(copy);
            self.throw_away(&folder);
            return Err(refusals::of_session(error));
        }
        Ok(folder)
    }

    /// The project in a folder beside the open one, for an agent. Its opening stays the same.
    pub fn look_beside(&mut self, folder: &Path) -> Result<ShownProject, Refusal> {
        let mut beside = self.beside.iter();
        let known = beside.position(|known| is_same_folder(&known.folder, folder));
        let place = known.unwrap_or_else(|| {
            self.beside.push(Beside::new(folder));
            self.beside.len() - 1
        });
        self.project_of(BESIDE + place as u64)
    }

    pub fn project_of(&mut self, opening: u64) -> Result<ShownProject, Refusal> {
        if let Some(open) = self.shown.project().filter(|open| open.opening == opening) {
            return Ok(open);
        }
        self.with_session(opening, |session| ShownProject::of(opening, session))
    }

    /// Deletes a copy that only this turn has worked on.
    pub fn remove_beside(&mut self, folder: &Path, turn: &str) -> Result<(), Refusal> {
        let _quiet = elsewhere::pause();
        let copy = self.projects.open(folder).map_err(refusals::of_project)?;
        let copy = EditingSession::new(copy);
        let mut later = copy.log().iter().skip(1);
        if later.any(|edit| edit.turn_id.as_deref() != Some(turn)) {
            return Err(refusals::worked_on());
        }
        drop(copy);
        self.throw_away(folder);
        Ok(())
    }

    fn throw_away(&self, folder: &Path) {
        self.projects.recents().forget(folder);
        if let Err(error) = fs::remove_dir_all(folder) {
            tracing::warn!("{} can't be removed: {error}", folder.display());
        }
    }

    /// Renames a project whether or not it is open.
    pub fn rename(&mut self, folder: &Path, name: &str) -> Result<(), Refusal> {
        let edit = rename(name);
        if self.is_open_at(folder) {
            return self.edit(&edit).map(drop);
        }
        let _quiet = elsewhere::pause();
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
        let _quiet = elsewhere::pause();
        let open = self.projects.open_last_good(folder);
        Ok(self.begin(EditingSession::new(open.map_err(refusals::of_project)?)))
    }

    fn is_open_at(&self, folder: &Path) -> bool {
        let is_folder = |open: &Opening| is_same_folder(folder, open.folder());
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
        if !folder.is_absolute() || !is_same_folder(folder, storage.folder()) {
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
            _known: elsewhere::note(&folder, &self.thread),
        };
        let opening = self.open.insert(opening);
        publish(&self.shown, opening)
    }

    pub fn close(&mut self) {
        if let Some(open) = self.open.take()
            && !self.projects.gives_way()
        {
            self.list_first(&open.session);
        }
        self.shown.hide();
        self.shown.snapshots.set(None);
        self.shown.history.set(None);
    }

    /// Puts the open project first in the recent ones.
    pub fn list_open_first(&self) {
        if let Some(open) = &self.open {
            self.list_first(&open.session);
        }
    }

    /// The project somebody worked in last comes first in the list, however long ago it was opened.
    fn list_first(&self, session: &EditingSession) {
        let folder = session.storage().folder();
        if folder.join("project.json").is_file() {
            let name = &session.project().name;
            self.projects.recents().touch(folder, name);
        }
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

    /// Makes an edit, and says what the canvas was if that changed.
    pub fn reshape(&mut self, edit: &Edit) -> Result<(ProjectSnapshot, Option<Reshaped>), Refusal> {
        let before = self
            .shown
            .project()
            .map(|open| Size::of_canvas(&open.project.canvas));
        let snapshot = self.edit(edit)?;
        let now = Size::of_canvas(&snapshot.project.canvas);
        let reshaped = self
            .opening()
            .zip(before)
            .filter(|(_, before)| *before != now);
        let reshaped = reshaped.map(|(opening, before)| Reshaped {
            opening,
            revision: history::stored(snapshot.revision),
            before,
            now,
        });
        Ok((snapshot, reshaped))
    }

    /// Finishes a new shape with whoever was seen, unless the film has another one by now.
    pub fn keep_people(&mut self, shape: &Reshaped, seen: &SeenInMedia) -> Result<(), Refusal> {
        self.with_session(shape.opening.id, |session| {
            if Size::of_canvas(&session.project().canvas) != shape.now {
                return Ok(());
            }
            let plan = keep_people(session.project(), shape.before, seen);
            if plan.ops.is_empty() {
                return Ok(());
            }
            let edit = Edit {
                summary: Some(plan.summary),
                finishes: Some(shape.revision),
                ..Edit::new(plan.ops.iter().map(JsonField::to_value).collect())
            };
            session.edit(&edit).map_err(refusals::of_session)?;
            Ok(())
        })?
    }

    /// Edits the project if it is still the same opening, for the user or as a part of an agent's
    /// turn. Gives the revision and the project after it. Nothing happens without ops.
    pub fn edit_in(
        &mut self,
        opening: &OpeningId,
        turn: Option<&str>,
        plan: impl FnOnce(&Arc<Project>, &Path) -> (Vec<Value>, String),
    ) -> Result<Option<(i64, Arc<Project>)>, Refusal> {
        self.with_session(opening.id, |session| {
            let (ops, summary) = plan(session.project(), &opening.folder);
            if ops.is_empty() {
                return Ok(None);
            }
            let edit = Edit {
                summary: Some(summary),
                agent: turn.map(AgentEdit::new),
                ..Edit::new(Value::Array(ops))
            };
            session.edit(&edit).map_err(refusals::of_session)?;
            Ok(Some((session.revision(), Arc::clone(session.project()))))
        })?
    }

    /// The project of this opening: the open one, or one beside it.
    pub fn opening_of(&self, opening: u64) -> Option<OpeningId> {
        let beside = || {
            let beside = self.beside.get(place_beside(opening)?)?;
            Some(OpeningId {
                id: opening,
                folder: beside.folder.clone(),
            })
        };
        let open = self.opening().filter(|open| open.id == opening);
        open.or_else(beside)
    }

    /// Works on the project of an opening, wherever it is open, and shows what changed.
    pub fn with_session<T>(
        &mut self,
        opening: u64,
        work: impl FnOnce(&mut EditingSession) -> T,
    ) -> Result<T, Refusal> {
        let place = place_beside(opening);
        let beside = place.and_then(|place| self.beside.get_mut(place));
        let is_it = |open: &&mut Opening| {
            let is_beside = |it: &&mut Beside| is_same_folder(&it.folder, open.folder());
            open.id == opening || beside.as_ref().is_some_and(is_beside)
        };
        if let Some(open) = self.open.as_mut().filter(is_it) {
            let before = open.session.revision();
            let done = match beside {
                Some(beside) => beside.work_in(&mut open.session, work),
                None => work(&mut open.session),
            };
            if open.session.revision() != before {
                publish(&self.shown, open);
            }
            return Ok(done);
        }
        let beside = beside.ok_or_else(refusals::project_was_closed)?;
        elsewhere::work_on(&self.projects, beside, work)
    }

    /// Hands the open project to another window's agent, which gives it back.
    pub(super) fn lend(&mut self, folder: &Path, to: &SyncSender<Loan>) {
        let is_wanted = |open: &mut Opening| is_same_folder(open.folder(), folder);
        let Some(open) = self.open.take_if(is_wanted) else {
            return;
        };
        let before = open.session.revision();
        let (loan, returned) = Loan::of(open);
        drop(to.send(loan));
        let Ok(open) = returned.recv() else {
            return self.close();
        };
        let open = self.open.insert(open);
        if open.session.revision() != before {
            publish(&self.shown, open);
        }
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
