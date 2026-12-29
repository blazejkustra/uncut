//! The plugins: what they are, what they may do and what they add.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginStatus {
    /// Allowed, or part of Uncut.
    Ready,
    NeedsApproval,
    /// Skipped. `problem` says why.
    Broken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginSource {
    User,
    Bundled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginOriginKind {
    Folder,
    Git,
    Catalog,
}

/// Where a plugin that Uncut installed came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginOrigin {
    pub kind: PluginOriginKind,
    /// A folder or the address of a git repository.
    pub source: String,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// The names of what a plugin adds as data.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributes {
    pub looks: Vec<String>,
    pub components: Vec<String>,
    pub rules: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shaders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub source: PluginSource,
    pub dir: String,
    pub status: PluginStatus,
    pub capabilities: Vec<String>,
    /// What allowing it means, a sentence each. Shown before the user allows it.
    pub asks: Vec<String>,
    pub tools: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PluginOrigin>,
    /// Uncut installed it, so Uncut can remove it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contributes: Option<Contributes>,
    /// Goes back with the approval, which is for these skills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Whether it starts a program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<bool>,
    /// The program it starts and its arguments. Shown whole before the user allows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// Stands for all that an approval is for. Goes back with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// An SVG as a data address. Only its shape is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// What the user was shown and allowed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovePlugin {
    pub id: String,
    pub dir: String,
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<String>,
    /// Of the plugin as it was shown. Without it nothing is allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichPlugin {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlugin {
    /// A folder's full path or the address of a git repository.
    pub source: String,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// Takes the place of a plugin with the same id that is part of Uncut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace_bundled: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstalled {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub plugins: Vec<PluginInfo>,
}

/// What the allowed plugins add. Looks, rules, filters and params are as in their manifests, with
/// `plugin` and `pluginName`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginContributions {
    pub looks: Vec<Value>,
    pub components: Vec<ContributedComponent>,
    pub rules: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<ContributedFilter>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shaders: Option<Vec<ContributedShader>>,
}

/// `plugins.addComponent` puts its scene script into the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContributedComponent {
    pub id: String,
    pub name: String,
    pub description: String,
    pub plugin: String,
    pub plugin_name: String,
    pub params: Value,
    pub defaults: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContributedFilter {
    pub id: String,
    pub name: String,
    pub description: String,
    pub plugin: String,
    pub plugin_name: String,
    pub look: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContributedShader {
    pub id: String,
    pub name: String,
    pub description: String,
    pub plugin: String,
    pub plugin_name: String,
    pub params: Vec<Value>,
    pub wgsl: String,
}

/// What the plugins' own programs found in the project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginChecks {
    pub checks: Vec<Value>,
    /// Why findings are missing.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddedComponent {
    /// In the project's folder.
    pub src: String,
    pub name: String,
    pub props: Value,
}

/// A plugin that comes with Uncut and is off until the user turns it on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub kind: String,
    pub capabilities: Vec<String>,
    pub tools: Vec<String>,
    pub runs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contributes: Option<Contributes>,
    /// The copy in use was made from the catalog. It may still need allowing.
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<PluginStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub plugins: Vec<CatalogEntry>,
    pub problems: Vec<String>,
}
