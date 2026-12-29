//! `skill_read`: the instructions of an installed skill.

use serde_json::json;
use uncut_compat::collation::compare;

use super::arguments::words;
use super::{Call, ToolAnswer};
use crate::hosts::InstalledSkill;
use crate::js::head;

const NEXT: &str = "Follow its rules for this task where the user's own direction doesn't decide (what the message sets wins); the critic checks its review checklist.";

pub async fn read(call: Call) -> ToolAnswer {
    let asked = words(&call.arguments, "name").unwrap_or_default();
    let asked = asked.strip_prefix('/').unwrap_or(asked);
    let installed = match &call.caller.hosts().skills {
        Some(host) => host.installed().await,
        None => Ok(Vec::new()),
    };
    let skills = match installed {
        Ok(skills) => skills,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    let Some(skill) = named(&skills, asked) else {
        let mut skills: Vec<_> = skills.iter().collect();
        skills.sort_by(|a, b| compare(&a.title, &b.title));
        let names: Vec<_> = skills.iter().map(|skill| skill.name.as_str()).collect();
        let names = match names.is_empty() {
            true => "none".to_string(),
            false => names.join(", "),
        };
        let asked = head(asked, 64);
        return ToolAnswer::refused(format!(
            "There's no skill \"{asked}\". The installed ones: {names}."
        ));
    };
    ToolAnswer::value(&json!({
        "name": skill.name,
        "title": skill.title,
        "description": skill.description,
        "from": format!("the plugin {}", skill.plugin),
        "instructions": skill.instructions,
        "next": NEXT,
    }))
}

fn named<'a>(skills: &'a [InstalledSkill], asked: &str) -> Option<&'a InstalledSkill> {
    let id = asked.strip_prefix("builtin-").unwrap_or(asked);
    let of_id = skills.iter().find(|skill| skill.name == id);
    of_id.or_else(|| {
        let title = asked.to_lowercase();
        skills
            .iter()
            .find(|skill| skill.title.to_lowercase() == title)
    })
}
