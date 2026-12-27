use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use uncut_model::Project;
use uncut_protocol::Answer;
use uncut_protocol::agent::Storyboard;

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

#[derive(Clone, Debug)]
pub struct FramesAsked {
    pub edit: Edit,
    pub frames: Vec<i64>,
    /// In pixels. The height follows.
    pub width: u32,
}

#[derive(Clone, Debug)]
pub struct Frame {
    /// The last one of the project when a later one was asked.
    pub number: i64,
    pub picture: Picture,
    /// What isn't drawn in it, and why.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum SheetOf {
    Edit(Edit),
    /// A media of the project, by its id.
    Media(Edit, String),
}

#[derive(Clone, Debug)]
pub struct SheetAsked {
    pub of: SheetOf,
    /// In frames of the project. None: all of it.
    pub range: Option<(i64, i64)>,
    pub columns: Option<u32>,
    pub cells: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub picture: Picture,
    pub columns: u32,
    pub frames: Vec<i64>,
}

/// Draws as the export draws, away from the preview.
pub trait FrameRenderer: Send + Sync {
    fn render_frames(&self, asked: FramesAsked) -> Answer<Vec<Frame>>;
    fn contact_sheet(&self, asked: SheetAsked) -> Answer<Sheet>;
    /// One still for each beat of a storyboard, in order.
    fn storyboard_stills(&self, edit: Edit, storyboard: Storyboard) -> Answer<Vec<Picture>>;
    /// What the critic looks at of a stretch of frames.
    fn critic_strips(&self, edit: Edit, range: Option<(i64, i64)>) -> Answer<Vec<Picture>>;
    /// Frames of a video file at these seconds.
    fn reference_frames(&self, video: PathBuf, seconds: Vec<f64>) -> Answer<Vec<Picture>>;
    /// Positions, motion or colours, with the arguments and the answer of the tool `measure`.
    fn measure(&self, edit: Edit, what: Value) -> Answer<Value>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphicSource {
    /// A scene script.
    Scene(String),
    /// The WGSL of an effect.
    Effect(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphicReport {
    /// It can't be used with one of these.
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    /// What it draws, for the tools that change single elements.
    pub elements: Vec<Value>,
    /// Its parameters, or its uniforms.
    pub parameters: Vec<Value>,
}

pub trait GraphicChecker: Send + Sync {
    /// Compiles it and draws it without showing it: the same frame has to come out the same.
    fn check(&self, folder: PathBuf, source: GraphicSource) -> Answer<GraphicReport>;
}

/// Arguments and answers are those of the tools `media_analyze`, `media_rank`, `beat_grid` and
/// `transcript_read`. A refusal's message is for the agent.
pub trait Analyzer: Send + Sync {
    fn analyze(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    fn rank(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    fn beat_grid(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    fn transcript(&self, edit: Edit, arguments: Value) -> Answer<Value>;
    /// Faces and subjects of a media, for the ops that follow them.
    fn vision(&self, edit: Edit, media: String) -> Answer<Value>;
}

#[derive(Clone, Debug)]
pub struct GenerationAsked {
    pub generator: String,
    pub folder: PathBuf,
    pub parameters: Value,
}

/// A skill that a plugin brings, as the agents are told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledSkill {
    pub name: String,
    pub description: String,
}

pub trait InstalledSkills: Send + Sync {
    /// Of the plugins that the user allowed, in the plugins' own order.
    fn installed(&self) -> Answer<Vec<InstalledSkill>>;
}

/// The services that make media on the user's own keys.
pub trait Generators: Send + Sync {
    fn list(&self) -> Answer<Vec<Value>>;
    /// The choices of a generator, its models for example.
    fn choices(&self, generator: String) -> Answer<Value>;
    /// In dollars, or none when the service doesn't say.
    fn price(&self, asked: GenerationAsked) -> Answer<Option<f64>>;
    /// The id of the job. The caller has asked the user before.
    fn start(&self, asked: GenerationAsked) -> Answer<String>;
    fn voices(&self) -> Answer<Vec<Value>>;
}
