//! `timeline_export`: the timeline as a file for another editor, next to `project.json`.

use serde_json::{Value, json};
use uncut_compat::text::trim;
use uncut_protocol::{ExportTimelineFile, SaveTimeline, call as ask};

use super::arguments::{check_flag, given, is_on};
use super::{Arguments, Call, ToolAnswer};
use crate::posix;

pub async fn export(call: Call) -> ToolAnswer {
    let ending = match ending(&call.arguments) {
        Ok(ending) => ending,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let file = file_name(&call.view.project.name, ending);
    let asked = SaveTimeline {
        output: posix::join(&call.view.folder.to_string_lossy(), &file),
        overwrite: Some(is_on(&call.arguments, "overwrite")),
    };
    match ask::<ExportTimelineFile>(&call.caller.hosts().client, asked).await {
        Ok(saved) => ToolAnswer::value(&json!({ "path": saved.path, "lost": saved.warnings })),
        Err(refusal) => {
            let mut answer = json!({ "refused": refusal.message });
            if refusal.reason == "exists" {
                answer["note"] = "Pass overwrite: true to replace it.".into();
            }
            ToolAnswer::refused_with(&answer)
        }
    }
}

fn ending(arguments: &Arguments) -> Result<&'static str, String> {
    let ending = match given(arguments, "format").map(Value::as_str) {
        None | Some(Some("fcpxml")) => "fcpxml",
        Some(Some("edl")) => "edl",
        Some(_) => return Err("format must be \"fcpxml\" or \"edl\".".into()),
    };
    check_flag(arguments, "overwrite")?;
    Ok(ending)
}

fn file_name(project: &str, ending: &str) -> String {
    let name = project.replace(['/', ':', '\\'], "-");
    let name = match trim(&name) {
        "" => "Timeline",
        name => name,
    };
    format!("{name}.{ending}")
}
