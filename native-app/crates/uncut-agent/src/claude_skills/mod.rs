//! The user's own Claude Code skills: found where Claude Code keeps them, and given to an agent as
//! small plugins with nothing but skills in them. Settings, hooks and permission rules that come
//! with a skill never reach the agent.

mod files;
mod find;
mod text;
mod trust;
mod write;

use std::path::PathBuf;

pub use find::{InstalledPlugin, Places, enabled_plugins, find};
pub use trust::{Asked, answer, trusted};
pub use write::write_plugins;

const OF_USER: &str = "user";
const OF_PROJECT: &str = "project";
/// Claude Code's name for the skills that come from the user's claude.ai account.
const SYNCED: &str = "anthropic-skills";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeSkill {
    /// What the user types after "/".
    pub id: String,
    pub plugin: String,
    pub name: String,
    pub description: String,
    /// Its folder, with links followed.
    pub folder: PathBuf,
    /// `SKILL.md` as it was read.
    text: String,
}

impl ClaudeSkill {
    /// As Claude Code's Skill tool calls it.
    pub fn full_name(&self) -> String {
        format!("{}:{}", self.plugin, self.name)
    }

    /// The user's or the project's. The others run only when the user names them.
    fn is_own(&self) -> bool {
        self.plugin == OF_USER || self.plugin == OF_PROJECT
    }
}

/// What the system prompt says of them.
pub fn prompt(skills: &[ClaudeSkill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let own = "\n\nThe user's own Claude Code skills (from this machine) are loaded too: Claude Code's Skill tool lists and runs them (names like user:<name>, project:<name>). Use one when the user asks for it or it clearly fits the task; Uncut's own skills (skill_read) still come first for video work.";
    let mut unlisted: Vec<&str> = Vec::new();
    for skill in skills.iter().filter(|skill| !skill.is_own()) {
        if !unlisted.contains(&skill.plugin.as_str()) {
            unlisted.push(&skill.plugin);
        }
    }
    if unlisted.is_empty() {
        return own.to_string();
    }
    format!(
        "{own} Installed but not listed: the skills of {}. The Skill tool runs one by its full name, <plugin>:<name>, when the user asks for it; if they don't give the exact name, ask them to pick it from the / menu.",
        unlisted.join(", ")
    )
}

/// The skills that a message calls with `/id`, unless Uncut has one of that name itself.
pub fn called<'a>(
    names: &[&str],
    skills: &'a [ClaudeSkill],
    own: &[String],
) -> Vec<&'a ClaudeSkill> {
    let mut called: Vec<&ClaudeSkill> = Vec::new();
    for name in names
        .iter()
        .filter(|name| !own.iter().any(|id| id == *name))
    {
        if let Some(skill) = skills.iter().find(|skill| skill.id == **name)
            && !called.contains(&skill)
        {
            called.push(skill);
        }
    }
    called
}

pub fn called_block(called: &[&ClaudeSkill]) -> String {
    let blocks = called.iter().map(|skill| {
        let (name, id) = (skill.full_name(), &skill.id);
        format!(
            "<claude-skill name=\"{name}\">\nThe user called their Claude Code skill /{id} for this message: run it with the Skill tool (skill \"{name}\") and follow it.\n</claude-skill>"
        )
    });
    blocks.collect::<Vec<_>>().join("\n\n")
}
