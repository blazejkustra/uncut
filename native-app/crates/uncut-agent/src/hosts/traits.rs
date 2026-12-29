use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use uncut_core::clip_box::Size;
use uncut_core::people::SeenInMedia;
use uncut_core::plan::{Sighted, ToSee};
use uncut_core::transcript::Speech;
use uncut_model::{Id, Project};
use uncut_protocol::Answer;

use super::ProjectView;

/// An encoded picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// "image/jpeg" for example.
    pub kind: &'static str,
    pub bytes: Vec<u8>,
}

/// A state of a project to draw or measure. It stays as it is whatever the user edits meanwhile.
#[derive(Clone, Debug)]
pub struct Edit {
    pub folder: PathBuf,
    pub revision: i64,
    pub project: Arc<Project>,
}

impl Edit {
    pub fn of(view: &ProjectView) -> Self {
        Self {
            folder: view.folder.clone(),
            revision: view.revision,
            project: Arc::clone(&view.project),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Heard {
    Speech(Box<Speech>),
    /// Nothing is said in it.
    Nothing {
        has_sound: bool,
    },
    /// Still transcribed after so many seconds: how far it is.
    NotYet {
        state: Value,
        waited: u64,
    },
    /// There is no transcript, and why.
    Failed(Value),
}

/// Where the shots of a video begin and end.
#[derive(Clone, Debug)]
pub enum Shots {
    /// In seconds of the media.
    Found(Vec<(f64, f64)>),
    NoPicture,
    /// Still looked for after so many seconds: how far it is.
    NotYet {
        state: Value,
        waited: u64,
    },
    Failed(String),
}

/// Arguments and answers are those of the tools `media_analyze`, `media_rank`, `beat_grid` and
/// `transcript_read`. A refusal's message is for the agent.
pub trait Analyzer: Send + Sync {
    fn analyze(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    fn rank(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    fn beat_grid(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    fn transcript(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    /// What is said in a media, for the tools that edit by it. The loudness is measured first.
    fn speech(&self, edit: Edit, media: Id) -> Answer<Heard>;
    fn shots(&self, edit: Edit, media: Id) -> Answer<Shots>;
    /// Measures what the project ducks under. What to tell the agent, or none when it was known.
    fn measure_ducking(&self, edit: Edit) -> Answer<Option<String>>;
    /// Looks at the footage for the ops that follow somebody or something in it.
    fn see(&self, edit: Edit, to_see: ToSee) -> Answer<Sighted>;
    /// Looks for whoever is in the shots of a film whose canvas had this size before.
    fn people(&self, edit: Edit, before: Size) -> Answer<SeenInMedia>;
}

/// A skill that a plugin brings, as the agents are told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledSkill {
    pub name: String,
    pub title: String,
    pub description: String,
    pub instructions: String,
    /// The name of the plugin that brings it.
    pub plugin: String,
}

pub trait InstalledSkills: Send + Sync {
    /// Of the plugins that the user allowed, in the plugins' own order.
    fn installed(&self) -> Answer<Vec<InstalledSkill>>;
}
