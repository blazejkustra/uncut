use std::path::PathBuf;

use indexmap::IndexMap;
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;
use uncut_core::plan::PluginLooks;
use uncut_core::plan::agent::ShaderDef;
use uncut_protocol::agent::IntendedFinding;
use uncut_protocol::agent::ScreenAsk;
use uncut_protocol::{Answer, SavedMulti};

use super::{Edit, Picture};

/// What the ops of an edit can name besides Uncut's own modules.
#[derive(Clone, Debug, Default)]
pub struct Kit {
    /// The text looks of the allowed plugins.
    pub looks: PluginLooks,
    /// The shader effects that clips carry, those of the project and those of the plugins.
    pub shaders: IndexMap<String, ShaderDef>,
}

#[derive(Clone, Debug)]
pub struct WrittenShader {
    pub def: ShaderDef,
    /// In the project's folder.
    pub file: String,
    pub has_replaced: bool,
    /// How it draws a sample picture.
    pub sample: Option<Picture>,
    /// Why it wasn't tried.
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ChecksAsked {
    /// Only these. None or empty: all of them.
    pub rules: Vec<String>,
    /// "warn" or "info".
    pub severity: Option<String>,
    /// How strict the rules about sound are, by name.
    pub sound: &'static str,
    /// Findings that the user wants to stay as they are.
    pub intended: Vec<IntendedFinding>,
}

/// What the critic is told besides what it sees.
#[derive(Clone, Debug, Default)]
pub struct Evidence {
    /// Findings of Uncut's rules, with their ids, keys and frames.
    pub findings: Vec<Value>,
    /// The sound in words, line by line.
    pub sound: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct PluginCall {
    pub tool: String,
    pub arguments: Map<String, Value>,
    pub folder: PathBuf,
    pub opening: u64,
    pub turn: String,
    pub work: CancellationToken,
}

/// A recording of a plugin that is in the project now.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginRecorded {
    /// As the agent reads it.
    pub note: Value,
    /// Of the edit, if the project changed.
    pub revision: Option<i64>,
    pub summary: String,
    /// The id of a media that is new.
    pub added: Option<String>,
}

/// A recording that the window made for a turn. It lies in the project's folder.
#[derive(Clone, Debug)]
pub struct TakeMade {
    pub path: PathBuf,
    /// The screen or window, as the user knows it.
    pub source: Option<String>,
    pub opening: u64,
    pub turn: String,
}

/// A recording of the screen without a window.
#[derive(Clone, Debug)]
pub struct ScreenWanted {
    pub project: PathBuf,
    pub fps: f64,
    pub asked: ScreenAsk,
    pub work: CancellationToken,
}

/// The recording in the project's media: the screen, and the microphone when it was recorded too.
#[derive(Clone, Debug)]
pub struct TakeAdded {
    pub saved: SavedMulti,
    pub revision: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginSaid {
    Text(String),
    Picture { kind: String, data: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginAnswered {
    pub said: Vec<PluginSaid>,
    pub is_error: bool,
    /// What it recorded, or why that isn't in the project.
    pub recorded: Option<Result<PluginRecorded, String>>,
}

/// What there is to make a film with, besides media.
pub trait Workshop: Send + Sync {
    /// Modules, shader effects and plugins as `modules_list` tells them.
    fn modules(&self, edit: Edit, kind: Option<String>) -> Answer<Vec<Value>>;
    fn kit(&self, edit: Edit) -> Answer<Kit>;
    /// Checks a shader effect, tries it and keeps it in the project. With the arguments of
    /// `shader_write`. A refusal says what is wrong with it.
    fn write_shader(&self, folder: PathBuf, arguments: Map<String, Value>)
    -> Answer<WrittenShader>;
    /// As `project_check` answers.
    fn check(&self, edit: Edit, asked: ChecksAsked) -> Answer<Value>;
    /// `sound` is how strict the rules about sound are, by name.
    fn evidence(&self, edit: Edit, sound: &'static str) -> Answer<Evidence>;
    /// The tools of the allowed plugins, as `tools/list` gives them.
    fn plugin_tools(&self) -> Answer<Vec<Value>>;
    /// None when no plugin has the tool.
    fn call_plugin(&self, call: PluginCall) -> Answer<Option<PluginAnswered>>;
    /// Whether `record_screen` works on this computer.
    fn records_screen(&self) -> bool;
    /// The file with the picture, and the name of what is in it.
    fn record_screen(&self, wanted: ScreenWanted) -> Answer<(PathBuf, String)>;
    /// Puts it into the project's media.
    fn add_take(&self, take: TakeMade) -> Answer<TakeAdded>;
}
