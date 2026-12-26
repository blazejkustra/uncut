//! The service layer's answers, from memory.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::json;
use uncut_core::Timeline;
use uncut_model::{AddMedia, InsertItem, JsonField as _, Modules, Object, Op, Project};
use uncut_protocol::{
    Answer, Client, DropPlace, Edit, Import, ImportStarted, NewProject, Payload, ProjectAt,
    ProjectSnapshot, Refusal, ServerInfo, Subscription, Wire,
};

use super::links;
use super::sample::{self, HOME, Start};

type Tell = Arc<dyn Fn(Result<Payload, Refusal>) + Send + Sync>;

pub struct Memory(Arc<Mutex<State>>);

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
}

impl Open {
    fn new(dir: String, project: Arc<Project>) -> Self {
        Self {
            dir,
            versions: vec![project],
            at: 0,
            revision: 1,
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
            file_problem: None,
        }
    }
}

pub fn modules() -> Modules {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/modules/builtin");
    Modules::load(&folder).unwrap_or_default()
}

impl Memory {
    pub fn new(start: Start) -> Self {
        let first = sample::first(start);
        let open = first.and_then(|dir| Some(Open::new(dir.to_string(), sample::open(dir)?)));
        Self(Arc::new(Mutex::new(State {
            open,
            listeners: Vec::new(),
            next: 0,
            modules: modules(),
        })))
    }

    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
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

    fn answer(&self, name: &str, input: Payload) -> Result<Payload, Refusal> {
        match name {
            "server.hello" => Ok(Box::new(ServerInfo {
                home: Some(HOME.to_string()),
                default_parent_dir: Some(format!("{HOME}/Movies")),
                ..ServerInfo::local(env!("CARGO_PKG_VERSION"))
            })),
            "recents.list" => Ok(Box::new(sample::recents())),
            "project.create" => {
                let new = *typed::<NewProject>(input)?;
                self.change(|state| create(state, &new))
            }
            "project.open" => {
                let ProjectAt { dir } = *typed::<ProjectAt>(input)?;
                self.change(|state| open(state, dir))
            }
            "project.close" => self.change(|state| {
                state.open = None;
                Ok(())
            }),
            "project.edit" => {
                let edit = *typed::<Edit>(input)?;
                self.change(|state| apply(state, &edit.ops))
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
                self.change(|state| take_files(state, &import))?;
                Ok(Box::new(ImportStarted {
                    job_id: "import-1".to_string(),
                }))
            }
            _ => Err(Refusal::new("unknown", format!("No method {name}"))),
        }
    }
}

fn typed<T: 'static>(input: Payload) -> Result<Box<T>, Refusal> {
    input
        .downcast()
        .map_err(|_| Refusal::new("internal", "The input has another type"))
}

fn opened(state: &mut State) -> Result<&mut Open, Refusal> {
    state
        .open
        .as_mut()
        .ok_or_else(|| Refusal::new("no-project", "No project is open."))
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
        .map_or((1920.0, 1080.0, 30.0), |it| (it.width, it.height, it.fps));
    let project = sample::empty(name, width, height, fps)
        .ok_or_else(|| Refusal::new("invalid", "That size doesn't work."))?;
    state.open = Some(Open::new(dir, project));
    Ok(())
}

fn open(state: &mut State, dir: String) -> Result<(), Refusal> {
    let project = sample::open(&dir)
        .ok_or_else(|| Refusal::new("missing", format!("There is no project at {dir}.")))?;
    state.open = Some(Open::new(dir, project));
    Ok(())
}

fn apply(state: &mut State, ops: &[Op]) -> Result<(), Refusal> {
    let project = opened(state)?.project().clone();
    let after = links::edit(&project, ops, &state.modules).map_err(|error| {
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
        if let Some(DropPlace {
            track: Some(track), ..
        }) = &import.drop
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

fn added(id: &str, path: &str) -> Result<Op, Refusal> {
    let file = Path::new(path);
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let kind = file.extension().unwrap_or_default().to_string_lossy();
    let kind = kind.to_lowercase();
    let kind = match kind.as_str() {
        it if VIDEO.contains(&it) => "video",
        it if SOUND.contains(&it) => "audio",
        _ => {
            let message = format!("{path} is of a kind that can't be imported.");
            return Err(Refusal::new("unsupported", message));
        }
    };
    let media = json!({
        "id": id, "kind": kind, "name": name, "path": path,
        "probe": { "frames": IMPORTED, "fps": 30, "width": 1920, "height": 1080, "hasAudio": true },
    });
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
        let answer = self.answer(wire.name, input);
        Box::pin(async move { answer })
    }

    fn subscribe_any(
        &self,
        _: Wire,
        _: Payload,
        event: Box<dyn Fn(Result<Payload, Refusal>) + Send + Sync>,
    ) -> Subscription {
        let tell: Tell = event.into();
        let (id, snapshot) = self.with(|state| {
            state.next += 1;
            state.listeners.push((state.next, tell.clone()));
            (state.next, state.open.as_ref().map(Open::snapshot))
        });
        tell(Ok(Box::new(snapshot)));
        let state = self.0.clone();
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
        Memory::new(Start::Film)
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
