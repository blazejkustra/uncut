//! The tools for graphics: writing one, and changing its parts on the timeline.

use serde_json::{Map, Value, json};
use uncut_compat::json::stringify;
use uncut_model::{Id, ItemType, Project};

use super::arguments::{given, words};
use super::{Arguments, Call, ToolAnswer, edit, graphic_file};
use crate::hosts::{Edit, GraphicReport};

const NOT_HERE: &str = "This build of Uncut can't run graphics.";

pub async fn write(mut call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().graphics.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let (arguments, folder) = (
        std::mem::take(&mut call.arguments),
        call.view.folder.clone(),
    );
    let written = tokio::task::spawn_blocking(move || {
        let asked = graphic_file::read(&arguments, &folder)?;
        let written = graphic_file::write(&folder, &asked)?;
        Ok::<_, String>((asked, written))
    });
    let (asked, written) = match written.await {
        Ok(Ok(written)) => written,
        Ok(Err(why)) => return ToolAnswer::refused(why),
        Err(_) => return ToolAnswer::refused("The graphic couldn't be written."),
    };
    let checked = host.check(Edit::of(&call.view), written.name.clone()).await;
    let report = match checked {
        Ok(report) => report,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    if let Some(problem) = &report.problem {
        return ToolAnswer::refused(format!(
            "Nothing was written: graphics/{} can't be drawn. {problem}",
            asked.name
        ));
    }
    let answer = answer(&asked, &report);
    written.keep();
    call.caller.wrote_graphic(asked.name).await;
    ToolAnswer::value(&answer)
}

fn answer(asked: &graphic_file::Asked, report: &GraphicReport) -> Value {
    let src = format!("graphics/{}", asked.name);
    let mut answer = json!({ "ok": true, "src": src });
    if let Some(from) = &asked.from {
        answer["editedFrom"] = format!("graphics/{from}").into();
        answer["point"] = format!(
            "Point the item at the new revision: update_item {{\"src\":\"{src}\"}} (the old file stays for earlier revisions)."
        )
        .into();
    }
    answer["bytes"] = asked.script.len().into();
    match report.elements.is_empty() {
        true => {
            answer["note"] = "No part has an id, so nothing of it can be moved or changed on the timeline. Give the parts that come and go an id, a name and at.".into();
        }
        false => answer["elements"] = report.elements.clone().into(),
    }
    if !report.missing_fonts.is_empty() {
        answer["fonts"] = fonts_note(&report.missing_fonts).into();
    }
    answer["next"] = format!(
        "Insert it with timeline_edit: {{\"op\":\"insert_item\",\"track\":\"<a video track>\",\"item\":{{\"id\":\"…\",\"type\":\"graphic\",\"src\":\"{src}\",\"start\":0,\"duration\":90}}}}"
    )
    .into();
    answer
}

fn fonts_note(missing: &[String]) -> String {
    let names: Vec<_> = missing.iter().map(|name| format!("\"{name}\"")).collect();
    let they = if missing.len() == 1 { "it" } else { "they" };
    format!(
        "Not available: {} (not bundled, not in the project's fonts folder, not installed), so {they} would fall back to another font and project_check fails. Use DM Sans, Inter, DM Mono or JetBrains Mono, or media_download the font's file (TTF, OTF, WOFF or WOFF2 of an OFL font) into the project's fonts folder.",
        names.join(", ")
    )
}

fn graphic_item(arguments: &Arguments, project: &Project) -> Result<Id, String> {
    let asked = given(arguments, "item");
    let id = asked.and_then(Value::as_str);
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    let item = items.find(|item| Some(item.id.as_str()) == id);
    let item = item.filter(|item| item.item_type == ItemType::Graphic && item.src.is_some());
    item.map(|item| item.id.clone()).ok_or_else(|| {
        let shown = asked.map_or("undefined".to_string(), stringify);
        format!("There's no graphic item {shown}; project_read lists the items.")
    })
}

pub async fn elements(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().graphics.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let item = match graphic_item(&call.arguments, &call.view.project) {
        Ok(item) => item,
        Err(why) => return ToolAnswer::refused(why),
    };
    match host.elements(Edit::of(&call.view), item).await {
        Ok(found) => ToolAnswer::value(&found),
        Err(refusal) => ToolAnswer::refused(refusal.message),
    }
}

/// Goes on as an edit of the timeline, so it has the same rules, card and undo as any other.
pub async fn edit_elements(mut call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().graphics.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let asked = graphic_item(&call.arguments, &call.view.project)
        .and_then(|item| Ok((item, changes_of(&call.arguments)?)));
    let (item, changes) = match asked {
        Ok(asked) => asked,
        Err(why) => return ToolAnswer::refused(why),
    };
    let planned = host.change_elements(Edit::of(&call.view), item, changes);
    let op = match planned.await {
        Ok(op) => op,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    let summary = words(&call.arguments, "summary").unwrap_or("Edited the graphic's elements");
    let mut arguments = Map::new();
    arguments.insert("summary".into(), summary.into());
    if let Some(base) = given(&call.arguments, "baseRevision") {
        arguments.insert("baseRevision".into(), base.clone());
    }
    arguments.insert("ops".into(), json!([op]));
    call.arguments = arguments;
    edit::edit(call).await
}

fn changes_of(arguments: &Arguments) -> Result<Vec<Map<String, Value>>, String> {
    let edits = given(arguments, "edits").and_then(Value::as_array);
    let edits = edits.filter(|edits| !edits.is_empty());
    let edits = edits.ok_or("edits must list at least one element.")?;
    let changes = edits.iter().map(|edit| edit.as_object().cloned());
    let changes: Option<Vec<_>> = changes.collect();
    changes.ok_or_else(|| "Every edit is an object with the element it changes.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_says_what_to_do_next() {
        let asked = graphic_file::Asked {
            name: "a-2.js".into(),
            script: "abc".into(),
            from: Some("a.js".into()),
        };
        let report = GraphicReport {
            missing_fonts: vec!["Papyrus".into()],
            elements: vec!["title".into()],
            ..GraphicReport::default()
        };
        let answer = answer(&asked, &report);
        assert_eq!(answer["src"], "graphics/a-2.js");
        assert_eq!(answer["bytes"], 3);
        assert_eq!(answer["elements"], json!(["title"]));
        assert!(answer["fonts"].as_str().unwrap().contains("so it would"));
        assert!(answer.get("note").is_none());
    }

    #[test]
    fn a_change_names_an_element() {
        let changes = |value: Value| changes_of(value.as_object().unwrap());
        assert!(changes(json!({ "edits": [] })).is_err());
        assert!(changes(json!({ "edits": ["title"] })).is_err());
        assert!(changes(json!({ "edits": [{ "element": "title" }] })).is_ok());
    }
}
