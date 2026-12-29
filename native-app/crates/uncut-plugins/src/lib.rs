//! Plugins: what they say about themselves, what the user allowed them, their programs, and the
//! work of the plugins that are part of Uncut. Making sounds and pictures with the user's keys.

mod approval;
mod checker;
mod contributions;
mod discovery;
mod folder;
pub mod generators;
mod group;
mod host;
mod icon;
pub mod install;
mod manifest;
mod service;
mod shipped;
mod starter;

pub use approval::{approval_of, asks, infos, is_approved, refusal, skills_hash};
pub use checker::check_plugin;
pub use contributions::{
    Component, Contributions, MOST_SCENE_BYTES, Reserved, Rule, Skill, read_contributions,
};
pub use discovery::{Broken, Discovery, Place, Plugin, Root, Tool, discover};
pub use folder::{Folder, ReadProblem};
pub use group::{Group, GroupId};
pub use host::{
    Allowed, CAPTURES, Call, Content, Guard, Host, LONGEST_LINE, MOST_PICTURE_BYTES, PluginResult,
    Progress, Requests, Spec, Step, Surroundings, context,
};
pub use icon::check_icon;
pub use manifest::{
    FORMAT, MANIFEST_FILE, Manifest, ManifestProblem, Program, SKILLS_PLUGIN, check_manifest,
};
pub use service::{
    AskVariables, Called, OwnCall, Places, PluginError, PluginReason, Plugins, Provider, Start,
};
pub use shipped::{bundled, catalog};
pub use starter::{Starter, starter_id, write_starter};
