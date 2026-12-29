use std::sync::Arc;

use serde_json::Value;
use uncut_model::{JsonField, Object, Project};

use super::{at_op, check_fields, optional_text, project_after};
use crate::plan::desk::Desk;
use crate::plan::insert_text::{Moves, PluginLooks, TextRequest};

const NAME: &str = "insert_text";
const FIELDS: [&str; 11] = [
    "op",
    "look",
    "text",
    "start",
    "duration",
    "id",
    "track",
    "style",
    "transform",
    "animation",
    "alone",
];

/// Plain ops for each `insert_text`, planned on the project as the ops before it leave it.
pub fn expand_texts(
    project: &Arc<Project>,
    ops: &[Value],
    plugins: &PluginLooks,
) -> Result<Vec<Value>, String> {
    let mut expanded = Vec::with_capacity(ops.len());
    for (index, raw) in ops.iter().enumerate() {
        let op = raw
            .as_object()
            .filter(|op| op.get("op") == Some(&NAME.into()));
        let Some(op) = op else {
            expanded.push(raw.clone());
            continue;
        };
        let insert = |request: TextRequest| {
            let desk = Desk::new(project_after(project, &expanded));
            desk.insert_text(&request, plugins)
        };
        let inserted = read(op).and_then(insert);
        let inserted = inserted.map_err(|why| at_op(index, NAME, why))?;
        expanded.extend(inserted.ops.iter().map(JsonField::to_value));
    }
    Ok(expanded)
}

fn read(op: &Object) -> Result<TextRequest, String> {
    check_fields(op, &FIELDS)?;
    let look = op.get("look").and_then(Value::as_str).ok_or(
        "look must be a text-style module id, e.g. text.big-title (modules_list kind \"text-style\").",
    )?;
    let frames = |key: &str| op.get(key).and_then(Value::as_f64);
    let (Some(start), Some(duration)) = (frames("start"), frames("duration")) else {
        return Err("start and duration are required (frames).".to_owned());
    };
    let text = optional_text(op, "text", "a string")?;
    let id = optional_text(op, "id", "a string")?;
    let object = |key: &str| match op.get(key) {
        Some(Value::Object(object)) => Ok(object.clone()),
        Some(_) => Err(format!("{key} must be an object.")),
        None => Ok(Object::new()),
    };
    let style = object("style")?;
    let transform = object("transform")?;
    let moves = match op.get("animation") {
        None => Moves::OfLook,
        Some(Value::Null) => Moves::None,
        Some(Value::Object(own)) => Moves::Own(own.clone()),
        Some(_) => return Err("animation must be {in?, out?} or null.".to_owned()),
    };
    if op.contains_key("track") {
        return Err("track isn't taken: insert_text picks a free text track (or adds one). Use insert_item to put text on a given track.".to_owned());
    }
    Ok(TextRequest {
        look: look.to_owned(),
        text: text.map(str::to_owned),
        start,
        duration,
        id: id.map(str::to_owned),
        id_base: None,
        style,
        transform,
        moves,
        alone: op.get("alone") == Some(&Value::Bool(true)),
    })
}
