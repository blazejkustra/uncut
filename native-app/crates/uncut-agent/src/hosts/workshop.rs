use std::path::PathBuf;

use indexmap::IndexMap;
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;
use uncut_core::plan::PluginLooks;
use uncut_core::plan::agent::ShaderDef;
use uncut_protocol::Answer;
use uncut_protocol::agent::IntendedFinding;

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

#[derive(Clone, Debug)]
pub struct PluginCall {
    pub tool: String,
    pub arguments: Map<String, Value>,
    pub folder: PathBuf,
    pub work: CancellationToken,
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
    /// It asks Uncut to bring in what it recorded.
    pub has_recorded: bool,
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
    /// The tools of the allowed plugins, as `tools/list` gives them.
    fn plugin_tools(&self) -> Answer<Vec<Value>>;
    /// None when no plugin has the tool.
    fn call_plugin(&self, call: PluginCall) -> Answer<Option<PluginAnswered>>;
}
