use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

use serde_json::Value;
use uncut_compat::json;
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Project};

use super::HistoryError;

/// The project at a revision: the project itself, which shares with others what they have in
/// common, or what was read of it.
#[derive(Clone, Debug)]
pub enum State {
    Project(Arc<Project>),
    Read(Arc<ReadState>),
}

#[derive(Debug)]
pub struct ReadState {
    json: Arc<Value>,
    project: OnceLock<Arc<Project>>,
}

impl State {
    pub fn json(&self) -> Arc<Value> {
        match self {
            Self::Project(project) => Arc::new(project.to_value()),
            Self::Read(read) => Arc::clone(&read.json),
        }
    }

    pub fn project(&self) -> Result<Arc<Project>, HistoryError> {
        let read = match self {
            Self::Project(project) => return Ok(Arc::clone(project)),
            Self::Read(read) => read,
        };
        if let Some(project) = read.project.get() {
            return Ok(Arc::clone(project));
        }
        let project = Arc::new(Project::from_value(Value::clone(&read.json))?);
        Ok(Arc::clone(read.project.get_or_init(|| project)))
    }

    pub(super) fn text(&self) -> String {
        json::stringify(&self.json())
    }

    pub(super) fn patch_to(&self, after: &Self) -> Patch {
        match (self, after) {
            (Self::Project(before), Self::Project(after)) => Patch::between_projects(before, after),
            _ => Patch::between(&self.json(), &after.json()),
        }
    }
}

impl From<&Arc<Value>> for State {
    fn from(json: &Arc<Value>) -> Self {
        Self::Read(Arc::new(ReadState {
            json: Arc::clone(json),
            project: OnceLock::new(),
        }))
    }
}

impl From<&Arc<Project>> for State {
    fn from(project: &Arc<Project>) -> Self {
        Self::Project(Arc::clone(project))
    }
}

/// The last few states that were made, so that an edit and an undo don't rebuild them.
#[derive(Debug)]
pub(super) struct RecentStates {
    kept: usize,
    states: VecDeque<(i64, State)>,
}

impl RecentStates {
    pub fn of(kept: usize) -> Self {
        Self {
            kept,
            states: VecDeque::new(),
        }
    }

    pub fn get(&self, revision: i64) -> Option<State> {
        let mut states = self.states.iter();
        let (_, state) = states.find(|(known, _)| *known == revision)?;
        Some(state.clone())
    }

    pub fn has(&self, revision: i64) -> bool {
        self.states.iter().any(|(known, _)| *known == revision)
    }

    pub fn remember(&mut self, revision: i64, state: State) {
        self.keep(|known| known != revision);
        self.states.push_back((revision, state));
        if self.states.len() > self.kept {
            self.states.pop_front();
        }
    }

    pub fn keep(&mut self, is_kept: impl Fn(i64) -> bool) {
        self.states.retain(|(revision, _)| is_kept(*revision));
    }

    pub fn clear(&mut self) {
        self.states.clear();
    }
}
