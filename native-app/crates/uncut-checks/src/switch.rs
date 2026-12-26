use uncut_model::{JsonField, Object, Project, UpdateProject};

use serde_json::Value;

use crate::check::Fix;
use crate::context::field;
use crate::registry::BUILT_IN;
use crate::run::disabled_rules;

/// The edit that turns a rule on or off for the project.
pub fn switch_rule(project: &Project, id: &str, is_on: bool) -> Fix {
    let mut disabled: Vec<&str> = Vec::new();
    for rule in disabled_rules(project).iter().map(String::as_str) {
        let is_kept = if is_on {
            rule != id
        } else {
            !disabled.contains(&rule)
        };
        if is_kept {
            disabled.push(rule);
        }
    }
    if !is_on && !disabled.contains(&id) {
        disabled.push(id);
    }
    let checks = project.checks.as_ref().map(JsonField::to_value);
    let mut checks = match checks {
        Some(Value::Object(checks)) => checks,
        _ => Object::new(),
    };
    checks.shift_remove("disabled");
    if !disabled.is_empty() {
        checks.insert("disabled".to_owned(), disabled.into());
    }
    let checks = if checks.is_empty() {
        Value::Null
    } else {
        Value::Object(checks)
    };
    let built_in = BUILT_IN.iter().find(|built_in| built_in.rule.id == id);
    let title = built_in.map_or(id, |built_in| built_in.rule.title);
    let turn = if is_on { "on" } else { "off" };
    Fix::new(
        format!("Turn {turn} the check \"{title}\""),
        vec![UpdateProject::new(field("checks", checks)).into()],
    )
}
