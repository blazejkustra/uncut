//! The service layer's answers, from memory.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::json;
use uncut_core::arrange::with_links;
use uncut_core::{Actor, Base, Timeline, apply_edit};
use uncut_model::{AddMedia, InsertItem, JsonField as _, Modules, Object, Op, Project};
use uncut_protocol::{
    Answer, BrokenProject, Client, DropPlace, Edit, Export, ExportAt, FailedFile, FootageFound,
    GoodVersion, HistoryState, Import, ImportResult, ImportStarted, MeasureLoudness,
    MeasuredExport, MeasuredLoudness, NewProject, Payload, ProjectAt, ProjectSnapshot,
    RecentMediaFound, RecentProject, Refusal, ServerInfo, Subscription, Wire,
};

use super::Fault;
use super::exports::Exports;
use super::imports::Imports;
use super::late::Late;
use super::sample::{self, HOME, Start};
use super::sounds;

/// How loud the mix of every project here is.
const MIX_LUFS: f64 = -20.0;

pub type Tell = Arc<dyn Fn(Result<Payload, Refusal>) + Send + Sync>;

/// Clones share one project.
#[derive(Clone)]
pub struct Memory {
    state: Arc<Mutex<State>>,
    exports: Exports,
    imports: Imports,
    late: Late,
    /// Each goes wrong once, except for `Fault::Open`, `Fault::Broken` and `Fault::Slow`.
    faults: Arc<Mutex<Vec<Fault>>>,
    has_projects: bool,
}

struct State {
    open: Option<Open>,
    listeners: Vec<(u64, Tell)>,
    next: u64,
    modules: Modules,
}

struct Open {
    dir: String,
    /// Every version, and which one shows.
    versions: Vec<Arc<Project>>,
    at: usize,
    revision: u64,
    file_problem: Option<String>,
}

impl Open {
    fn new(dir: String, project: Arc<Project>) -> Self {
        Self {
            dir,
            versions: vec![project],
            at: 0,
            revision: 1,
            file_problem: None,
        }
    }

    fn project(&self) -> &Arc<Project> {
        &self.versions[self.at]
    }

    fn keep(&mut self, project: Arc<Project>) {
        self.versions.truncate(self.at + 1);
        self.versions.push(project);
        self.at += 1;
        self.revision += 1;
    }

    fn step(&mut self, to: Option<usize>, problem: &str) -> Result<(), Refusal> {
        let to = to
            .filter(|at| *at < self.versions.len())
            .ok_or_else(|| Refusal::new("nothing", problem))?;
        self.at = to;
        self.revision += 1;
        Ok(())
    }

    fn snapshot(&self) -> ProjectSnapshot {
        ProjectSnapshot {
            dir: self.dir.clone(),
            project: self.project().clone(),
            revision: self.revision,
            can_undo: self.at > 0,
            can_redo: self.at + 1 < self.versions.len(),
            undo_stop: None,
            history_problem: None,
            file_problem: self.file_problem.clone(),
        }
    }
}

pub fn modules() -> Modules {
    uncut_server::modules(None).unwrap_or_default()
}

impl Memory {
    pub fn new(start: Start, faults: Vec<Fault>) -> Self {
        let first = sample::first(start);
        let open = first.and_then(|dir| Some(Open::new(dir.to_string(), sample::open(dir)?)));
        let state = State {
            open,
            listeners: Vec::new(),
            next: 0,
            modules: modules(),
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            exports: Exports::new(faults.contains(&Fault::Export)),
            imports: Imports::default(),
            late: Late::default(),
            faults: Arc::new(Mutex::new(faults)),
            has_projects: start != Start::New,
        }
    }

    fn broken(&self, dir: &str) -> Option<BrokenProject> {
        let is_broken_open = self.with(|state| {
            let open = state.open.as_ref();
            open.is_some_and(|open| open.dir == dir && open.file_problem.is_some())
        });
        (is_broken_open || self.is_faulty(Fault::Broken)).then(|| BrokenProject {
            why: WHY_BROKEN.to_string(),
            last_good: Some(GoodVersion {
                at: "2026-08-11T14:03:00.000Z".to_string(),
                label: "Move the title".to_string(),
            }),
        })
    }

    pub fn project(&self) -> Option<Arc<Project>> {
        self.with(|state| Some(state.open.as_ref()?.project().clone()))
    }

    pub fn dir(&self) -> Option<String> {
        self.with(|state| Some(state.open.as_ref()?.dir.clone()))
    }

    pub fn revision(&self) -> u64 {
        self.with(|state| state.open.as_ref().map_or(0, |open| open.revision))
    }

    /// The revision with the edit in it, if it could be made.
    pub fn edit(&self, ops: &[Op]) -> Option<u64> {
        self.change(|state| apply(state, ops)).ok()?;
        Some(self.revision())
    }

    pub fn undo(&self) -> bool {
        self.answer("project.undo", Box::new(())).is_ok()
    }

    pub fn redo(&self) -> bool {
        self.answer("project.redo", Box::new(())).is_ok()
    }

    /// Calls after every change, for as long as the project's window is open.
    pub fn watch(&self, changed: impl Fn() + Send + Sync + 'static) {
        self.with(|state| {
            state.next += 1;
            state
                .listeners
                .push((state.next, Arc::new(move |_| changed())));
        });
    }

    /// Puts a longer cut before the film's first version, as if it was cut down from it.
    pub fn start_from_long_cut(&self) -> Option<(Arc<Project>, Arc<Project>)> {
        self.with(|state| {
            let open = state.open.as_mut()?;
            let now = open.project().clone();
            let before = sample::long_cut(&now.name)?;
            open.versions = vec![before.clone(), now.clone()];
            open.at = 1;
            Some((before, now))
        })
    }

    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Changes the project and tells every window that shows it.
    fn change(
        &self,
        change: impl FnOnce(&mut State) -> Result<(), Refusal>,
    ) -> Result<Payload, Refusal> {
        let (snapshot, listeners) = self.with(|state| {
            change(state)?;
            let snapshot = state.open.as_ref().map(Open::snapshot);
            let listeners: Vec<Tell> = state.listeners.iter().map(|it| it.1.clone()).collect();
            Ok((snapshot, listeners))
        })?;
        for tell in listeners {
            tell(Ok(Box::new(snapshot.clone())));
        }
        Ok(match snapshot {
            Some(snapshot) => Box::new(snapshot),
            None => Box::new(()),
        })
    }

    fn is_faulty(&self, fault: Fault) -> bool {
        let faults = self.faults.lock().unwrap_or_else(PoisonError::into_inner);
        faults.contains(&fault)
    }

    /// True the first time for a fault this app was started with.
    fn goes_wrong(&self, fault: Fault) -> bool {
        let mut faults = self.faults.lock().unwrap_or_else(PoisonError::into_inner);
        let before = faults.len();
        faults.retain(|it| *it != fault);
        faults.len() < before
    }

    fn bring_in(&self, import: &Import) -> Result<ImportResult, String> {
        let (known, unknown): (Vec<String>, Vec<String>) = import
            .paths
            .iter()
            .cloned()
            .partition(|path| kind_of(path).is_some());
        let failed = unknown.into_iter().map(|path| FailedFile {
            path,
            message: "It has no pictures or sound Uncut can read.".to_string(),
        });
        let result = ImportResult {
            failed: failed.collect(),
            ..ImportResult::default()
        };
        if !known.is_empty() {
            let import = Import {
                paths: known,
                drop: import.drop.clone(),
            };
            let taken = self.change(|state| take_files(state, &import));
            taken.map_err(|refusal| refusal.message)?;
        }
        Ok(result)
    }

    fn answer(&self, name: &str, input: Payload) -> Result<Payload, Refusal> {
        match name {
            "server.hello" => Ok(Box::new(ServerInfo {
                home: Some(HOME.to_string()),
                default_parent_dir: Some(format!("{HOME}/Movies")),
                ..ServerInfo::local(env!("CARGO_PKG_VERSION"))
            })),
            "recents.list" if self.goes_wrong(Fault::Recents) => {
                let message = "The list of projects can't be read.";
                Err(Refusal::new("io", message))
            }
            "recents.list" if !self.has_projects => Ok(Box::<Vec<RecentProject>>::default()),
            "recents.list" => Ok(Box::new(sample::recents())),
            "project.create" => {
                let new = *typed::<NewProject>(input)?;
                self.change(|state| create(state, &new))
            }
            "project.broken" => {
                let ProjectAt { dir } = *typed::<ProjectAt>(input)?;
                Ok(Box::new(self.broken(&dir)))
            }
            "project.openLastGood" => {
                let ProjectAt { dir } = *typed::<ProjectAt>(input)?;
                self.goes_wrong(Fault::Broken);
                self.change(
                    |state| match state.open.as_mut().filter(|it| it.dir == dir) {
                        Some(open) => {
                            open.file_problem = None;
                            Ok(())
                        }
                        None => open(state, dir),
                    },
                )
            }
            "project.open" => {
                let ProjectAt { dir } = *typed::<ProjectAt>(input)?;
                if self.is_faulty(Fault::Broken) && dir == sample::last() {
                    return Err(Refusal::new("invalid", WHY_BROKEN));
                }
                let is_gone = self.is_faulty(Fault::Open) && dir == sample::last();
                self.change(|state| match is_gone {
                    true => Err(no_project_at(&dir)),
                    false => open(state, dir),
                })
            }
            "project.close" => self.change(|state| {
                state.open = None;
                Ok(())
            }),
            "project.edit" => {
                let edit = *typed::<Edit>(input)?;
                if self.goes_wrong(Fault::Save) {
                    let message = "The disk is full. Free some space, then try again.";
                    return Err(Refusal::new("io", message));
                }
                let breaks = self.goes_wrong(Fault::File);
                self.change(|state| {
                    apply(state, &edit.ops)?;
                    opened(state)?.file_problem = breaks.then(|| BROKEN.to_string());
                    Ok(())
                })
            }
            "project.undo" => self.change(|state| {
                let open = opened(state)?;
                open.step(open.at.checked_sub(1), "Nothing to undo")
            }),
            "project.redo" => self.change(|state| {
                let open = opened(state)?;
                open.step(Some(open.at + 1), "Nothing to redo")
            }),
            "media.import" => {
                let import = *typed::<Import>(input)?;
                let dir = self.dir().ok_or_else(no_project)?;
                let (this, total) = (self.clone(), import.paths.len());
                let is_full = self.goes_wrong(Fault::Import);
                let job_id = self.imports.start(dir, total, move || match is_full {
                    true => Err("The disk is full. Free some space, then try again.".to_string()),
                    false => this.bring_in(&import),
                });
                Ok(Box::new(ImportStarted { job_id }))
            }
            "export.start" => {
                let export = *typed::<Export>(input)?;
                let (dir, project) = self.with(|state| {
                    let open = opened(state)?;
                    Ok((open.dir.clone(), open.project().clone()))
                })?;
                let started = self.exports.start(dir, &project, export)?;
                Ok(Box::new(started))
            }
            "footage.search" => Ok(Box::new(FootageFound { hits: Vec::new() })),
            "media.recent" => Ok(Box::new(RecentMediaFound {
                entries: Vec::new(),
            })),
            name if name.starts_with("library.") => sounds::answer(name, input),
            "export.loudness" => {
                let asked = typed::<MeasureLoudness>(input)?;
                Ok(Box::new(MeasuredLoudness {
                    gain_db: Some(asked.target_lufs - MIX_LUFS),
                    lufs: Some(MIX_LUFS),
                    cancelled: None,
                }))
            }
            "export.measure" => Ok(Box::new(MeasuredExport::default())),
            "export.stopMeasuring" => Ok(Box::new(())),
            "export.cancel" => {
                self.exports.cancel(&typed::<ExportAt>(input)?.job_id)?;
                Ok(Box::new(()))
            }
            _ => Err(Refusal::new("unknown", format!("No method {name}"))),
        }
    }
}

const LATE: Duration = Duration::from_millis(1500);
const WHY_BROKEN: &str = "The clip \"Blue hour\" at 0:12 on the track \"Footage\": its duration \
                          must be a number.";
const BROKEN: &str = "Another app changed this project's file. The clip \"Blue hour\" at \
                      0:12 on the track \"Footage\": its duration must be a number. Uncut keeps the \
                      last version that worked, and can't save until this is settled.";

fn no_project() -> Refusal {
    Refusal::new("no-project", "No project is open.")
}

fn no_project_at(dir: &str) -> Refusal {
    Refusal::new("missing", format!("There is no project at {dir}."))
}

pub(super) fn typed<T: 'static>(input: Payload) -> Result<Box<T>, Refusal> {
    input
        .downcast()
        .map_err(|_| Refusal::new("internal", "The input has another type"))
}

fn opened(state: &mut State) -> Result<&mut Open, Refusal> {
    state.open.as_mut().ok_or_else(no_project)
}

fn create(state: &mut State, new: &NewProject) -> Result<(), Refusal> {
    let name = new.name.trim();
    if name.is_empty() || name.contains('/') {
        let message = "Give the project a name without slashes.";
        return Err(Refusal::new("invalid-name", message));
    }
    let dir = format!("{}/{name}.uncut", new.parent_dir);
    if sample::open(&dir).is_some() {
        let message = format!("There is already a project called {name} in that folder.");
        return Err(Refusal::new("exists", message));
    }
    let (width, height, fps) = new
        .canvas
        .as_ref()
        .map_or((1920.0, 1080.0, 30.0), |it| (it.width, it.height, it.fps));
    let title = new.title.as_deref().unwrap_or(name);
    let project = sample::empty(title, width, height, fps)
        .ok_or_else(|| Refusal::new("invalid", "That size doesn't work."))?;
    state.open = Some(Open::new(dir, project));
    Ok(())
}

fn open(state: &mut State, dir: String) -> Result<(), Refusal> {
    let project = sample::open(&dir).ok_or_else(|| no_project_at(&dir))?;
    state.open = Some(Open::new(dir, project));
    Ok(())
}

fn apply(state: &mut State, ops: &[Op]) -> Result<(), Refusal> {
    let project = opened(state)?.project().clone();
    let ops = with_links(&project, ops).map_err(|why| Refusal::new("invalid-edit", why))?;
    let edited = apply_edit(Base::Project(&project), &ops, Actor::User, &state.modules);
    let after = edited.map_err(|error| {
        let why = error.problems.first().map(|problem| &problem.message);
        let message = why.map_or(error.message.clone(), |why| {
            format!("{}: {why}", error.message)
        });
        Refusal::new("invalid-edit", message)
    })?;
    opened(state)?.keep(after);
    Ok(())
}

const VIDEO: [&str; 4] = ["mov", "mp4", "m4v", "webm"];
const PHOTO: [&str; 4] = ["jpg", "jpeg", "png", "heic"];
const SOUND: [&str; 4] = ["wav", "mp3", "m4a", "aac"];
const IMPORTED: f64 = 150.0;

fn take_files(state: &mut State, import: &Import) -> Result<(), Refusal> {
    let project = opened(state)?.project().clone();
    let count = project.media.len();
    let mut placed = 0;
    let mut ops = Vec::new();
    let mut frame = import.drop.as_ref().map_or(0.0, |drop| drop.frame);
    for (index, path) in import.paths.iter().enumerate() {
        let id = format!("import-{}", count + index);
        ops.push(added(&id, path)?);
        let drop = import.drop.as_ref();
        if let Some(DropPlace {
            track: Some(track), ..
        }) = drop.filter(|drop| drop.inside.is_empty())
        {
            let mut item = object(json!({
                "id": format!("{id}-clip"), "type": "clip", "media": id, "in": 0,
                "duration": IMPORTED,
            }));
            let place = main_place(&project, track, frame);
            if place.is_none() {
                item.insert("start".into(), json!(frame));
            }
            let mut op = InsertItem::new(track.clone(), item);
            op.index = place.map(|place| (place + placed) as f64);
            ops.push(op.into());
            frame += IMPORTED;
            placed += 1;
        }
    }
    apply(state, &ops)
}

/// Before which item of the main track a frame is. Other tracks have starts instead.
fn main_place(project: &Arc<Project>, track: &str, frame: f64) -> Option<usize> {
    let index = project.tracks.iter().position(|it| it.id == *track)?;
    let timeline = Timeline::new(project);
    let starts = timeline.layout().starts(index);
    let is_main = project.tracks[index].is_main();
    is_main.then(|| starts.iter().take_while(|start| **start < frame).count())
}

fn kind_of(path: &str) -> Option<&'static str> {
    let kind = Path::new(path)
        .extension()?
        .to_string_lossy()
        .to_lowercase();
    match kind.as_str() {
        it if VIDEO.contains(&it) => Some("video"),
        it if SOUND.contains(&it) => Some("audio"),
        it if PHOTO.contains(&it) => Some("image"),
        _ => None,
    }
}

fn added(id: &str, path: &str) -> Result<Op, Refusal> {
    let file = Path::new(path);
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let kind = kind_of(path).ok_or_else(|| {
        let message = format!("{path} is of a kind that can't be imported.");
        Refusal::new("unsupported", message)
    })?;
    let probe = match kind {
        "image" => json!({ "width": 1920, "height": 1080 }),
        _ => {
            json!({ "frames": IMPORTED, "fps": 30, "width": 1920, "height": 1080, "hasAudio": true })
        }
    };
    let media = json!({ "id": id, "kind": kind, "name": name, "path": path, "probe": probe });
    let op = json!({ "media": media });
    AddMedia::from_value(op)
        .map(Into::into)
        .map_err(|error| Refusal::new("internal", error.to_string()))
}

fn object(value: serde_json::Value) -> Object {
    match value {
        serde_json::Value::Object(object) => object,
        _ => Object::new(),
    }
}

impl Client for Memory {
    fn call_any(&self, wire: Wire, input: Payload) -> Answer<Payload> {
        let is_late = matches!(wire.name, "project.open" | "project.edit" | "recents.list");
        if !is_late || !self.is_faulty(Fault::Slow) {
            let answer = self.answer(wire.name, input);
            return Box::pin(async move { answer });
        }
        let (send, answer) = tokio::sync::oneshot::channel();
        let this = self.clone();
        self.late.after(LATE, move || {
            send.send(this.answer(wire.name, input)).ok();
        });
        let never = || Refusal::new("internal", "Nobody answered.");
        Box::pin(async move { answer.await.unwrap_or_else(|_| Err(never())) })
    }

    fn subscribe_any(
        &self,
        wire: Wire,
        _: Payload,
        event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
    ) -> Subscription {
        let tell: Tell = event.into();
        if wire.name == "export.jobs" {
            return self.exports.watch(tell);
        }
        if wire.name == "history.subscribe" {
            tell(Ok(Box::new(None::<HistoryState>)));
            return Subscription(None);
        }
        if wire.name == "media.jobs" {
            return self.imports.watch(tell);
        }
        let (id, snapshot) = self.with(|state| {
            state.next += 1;
            state.listeners.push((state.next, tell.clone()));
            (state.next, state.open.as_ref().map(Open::snapshot))
        });
        tell(Ok(Box::new(snapshot)));
        let state = self.state.clone();
        Subscription(Some(Box::new(move || {
            if let Ok(mut state) = state.lock() {
                state.listeners.retain(|(listener, _)| *listener != id);
            }
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uncut_model::{DeleteItem, Edge, SplitItem, TrimItem};

    fn film() -> Memory {
        Memory::new(Start::Film, Vec::new())
    }

    fn edit(memory: &Memory, op: impl Into<Op>) -> Arc<Project> {
        let ops = [op.into()];
        let changed = memory.change(|state| apply(state, &ops));
        assert!(changed.is_ok(), "{:?}", changed.err());
        memory.with(|state| state.open.as_ref().unwrap().project().clone())
    }

    fn starts(project: &Project, track: &str) -> Vec<f64> {
        let track = project.tracks.iter().find(|it| it.id == track).unwrap();
        let starts = track.items.iter().filter_map(|item| item.start);
        let mut starts: Vec<f64> = starts.collect();
        starts.sort_by(f64::total_cmp);
        starts
    }

    #[test]
    fn a_trim_of_a_shot_takes_its_voice_and_all_later_voices_along() {
        let project = edit(&film(), TrimItem::new("shot-1".into(), Edge::End, 15.0));
        let voices = starts(&project, "voice");
        assert_eq!(voices[..3], [0.0, 90.0, 195.0]);
    }

    #[test]
    fn a_split_and_a_delete_take_the_voice_along() {
        let memory = film();
        let project = edit(
            &memory,
            SplitItem::new("shot-2".into(), 40.0, "shot-7".into()),
        );
        assert_eq!(starts(&project, "voice").len(), 7);
        let project = edit(&memory, DeleteItem::new("shot-7".into()));
        assert_eq!(starts(&project, "voice").len(), 6);
    }

    #[test]
    fn undo_goes_back_and_redo_forward() {
        let memory = film();
        edit(&memory, DeleteItem::new("title-1".into()));
        assert!(memory.answer("project.undo", Box::new(())).is_ok());
        assert!(memory.answer("project.undo", Box::new(())).is_err());
        assert!(memory.answer("project.redo", Box::new(())).is_ok());
        assert!(memory.answer("project.redo", Box::new(())).is_err());
    }
}
