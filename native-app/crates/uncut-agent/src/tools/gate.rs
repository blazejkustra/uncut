//! What the access of a chat lets Uncut's own tools do.

use serde_json::Value;
use uncut_core::words::{announce_op, describe_op};
use uncut_model::{JsonField, Op, Project};

use super::Arguments;
use super::arguments::text;
use super::format::label_of;
use crate::js::head;
use crate::message::lines::BIG_EDIT_OPS;
use crate::permissions::Access;

/// Tools that read, look, ask and plan, and change nothing.
pub(super) const LOOKING: [&str; 24] = [
    "project_read",
    "modules_list",
    "render_frames",
    "media_analyze",
    "media_rank",
    "transcript_read",
    "project_check",
    "library_search",
    "media_search",
    "contact_sheet",
    "ui_show",
    "ask_user",
    "brief_write",
    "storyboard_propose",
    "review_submit",
    "brand_read",
    "reference_frames",
    "beat_grid",
    "skill_read",
    "docs_read",
    "plan_read",
    "project_peek",
    "measure",
    "graphic_elements",
];
const LINES_SHOWN: usize = 8;

/// A change that the user is asked about first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BigChange {
    pub text: String,
    pub lines: Vec<String>,
}

pub(crate) enum Gate {
    Open,
    Refused(String),
    Asks(BigChange),
}

pub(crate) fn gate(access: Access, tool: &str, arguments: &Arguments, project: &Project) -> Gate {
    match access {
        Access::Auto => Gate::Open,
        Access::Look if LOOKING.contains(&tool) || is_dry_run(tool, arguments) => Gate::Open,
        Access::Look => Gate::Refused(format!(
            "Not done: the user set this chat to \"Look only\", so you can read and look but not change anything ({tool} refused). Say what you would do instead; they can switch to \"Auto\" or \"Ask first\" in the composer."
        )),
        Access::Ask => big_change(tool, arguments, project).map_or(Gate::Open, Gate::Asks),
    }
}

fn is_dry_run(tool: &str, arguments: &Arguments) -> bool {
    tool == "timeline_edit" && arguments.get("dryRun") == Some(&Value::Bool(true))
}

/// Another shape of the film, cuts by transcript, and edits that remove something, change the
/// project's settings or have many ops.
pub(crate) fn big_change(
    tool: &str,
    arguments: &Arguments,
    project: &Project,
) -> Option<BigChange> {
    if arguments.get("dryRun") == Some(&Value::Bool(true)) {
        return None;
    }
    if tool == "format_change" {
        let is_here = text(arguments, "where") == Some("here");
        let format = label_of(arguments).filter(|_| is_here)?;
        return Some(BigChange {
            text: format!("Fit the whole film to {format}"),
            lines: Vec::new(),
        });
    }
    if tool == "transcript_edit" {
        let arguments = Value::Object(arguments.clone());
        return Some(BigChange {
            text: crate::labels::done(tool, &arguments, Default::default()),
            lines: Vec::new(),
        });
    }
    let ops = arguments
        .get("ops")
        .filter(|_| tool == "timeline_edit")?
        .as_array()?;
    let removes = |op: &Value| {
        let name = op["op"].as_str().unwrap_or_default();
        name.starts_with("delete_") || name == "update_project"
    };
    if ops.len() <= BIG_EDIT_OPS && !ops.iter().any(removes) {
        return None;
    }
    let mut lines: Vec<_> = ops
        .iter()
        .take(LINES_SHOWN)
        .map(|op| ahead(op, project))
        .collect();
    if ops.len() > LINES_SHOWN {
        lines.push(format!("and {} more", ops.len() - LINES_SHOWN));
    }
    let summary = arguments
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let summary = match uncut_compat::text::trim(summary) {
        "" => "an edit",
        summary => summary,
    };
    let count = match ops.len() {
        1 => "1 change".to_string(),
        count => format!("{count} changes"),
    };
    Some(BigChange {
        text: format!("Apply \"{}\" ({count})", head(summary, 120)),
        lines,
    })
}

fn ahead(op: &Value, project: &Project) -> String {
    let read = Op::from_value(op.clone());
    read.map_or_else(|_| name_of(op), |op| announce_op(&op, project))
}

fn name_of(op: &Value) -> String {
    op["op"].as_str().unwrap_or("edit").to_string()
}

/// An op as the history says it, or its name when it can't be read.
pub(super) fn in_words(op: &Value, project: &Project) -> String {
    let read = Op::from_value(op.clone());
    read.map_or_else(|_| name_of(op), |op| describe_op(&op, project, None))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn is_big(ops: Value) -> bool {
        let project = Project::from_value(json!({
            "format": "uncut/0", "name": "A", "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [], "tracks": [],
        }));
        let arguments = json!({ "summary": "s", "ops": ops });
        big_change(
            "timeline_edit",
            arguments.as_object().unwrap(),
            &project.unwrap(),
        )
        .is_some()
    }

    #[test]
    fn removals_settings_and_many_ops_are_big() {
        let small = json!({ "op": "trim_item", "item": "a", "frames": 1 });
        assert!(!is_big(json!([small])));
        assert!(!is_big(Value::Array(vec![small.clone(); BIG_EDIT_OPS])));
        assert!(is_big(Value::Array(vec![small.clone(); BIG_EDIT_OPS + 1])));
        assert!(is_big(json!([small, { "op": "delete_item", "item": "a" }])));
        assert!(is_big(json!([{ "op": "update_project", "set": {} }])));
    }

    #[test]
    fn another_shape_is_asked_about_unless_it_is_a_copy() {
        let project = Project::from_value(json!({
            "format": "uncut/0", "name": "A", "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [], "tracks": [],
        }));
        let project = project.unwrap();
        let asked = |to: &str| {
            let arguments = json!({ "format": "9:16", "where": to });
            let change = big_change("format_change", arguments.as_object().unwrap(), &project);
            change.map(|change| change.text)
        };
        assert_eq!(asked("here").as_deref(), Some("Fit the whole film to 9:16"));
        assert_eq!(asked("copy"), None);
    }
}
