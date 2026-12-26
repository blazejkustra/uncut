//! What a project may be made with. So far these are the skills of the allowed plugins: kits and
//! skills of the user's own aren't read yet.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::text::compare;
use uncut_plugins::{PluginError, Plugins, Skill};

pub(crate) async fn get(plugins: Arc<Plugins>) -> Result<Value, PluginError> {
    let mut skills = plugins.skills().await;
    skills.sort_by(|a, b| compare(&a.title, &b.title));
    let skills: Vec<_> = skills.iter().map(shown).collect();
    Ok(json!({
        "kits": [],
        "skills": skills,
        "active": { "kit": null, "skills": [] },
        "files": {},
    }))
}

fn shown(skill: &Skill) -> Value {
    let mut shown = json!({
        "id": skill.name,
        "name": skill.title,
        "scope": "global",
        "description": skill.description,
        "body": skill.instructions,
        "plugin": skill.plugin,
        "pluginName": skill.plugin_name,
    });
    if skill.is_of_uncut {
        shown["builtin"] = true.into();
    }
    shown
}
