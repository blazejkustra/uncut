//! `modules_list`, `shader_write` and the tools of plugins.

use serde_json::{Map, Value, json};
use uncut_compat::json::is_truthy;
use uncut_compat::text::utf16_len;
use uncut_protocol::Refusal;
use uncut_protocol::agent::TurnEdit;

use super::{Call, ToolAnswer, ToolPart, arguments};
use crate::hosts::{Edit, PluginAnswered, PluginCall, PluginSaid, WrittenShader};
use crate::js::head;

pub(super) const NOT_HERE: &str = "Nothing here knows the modules and plugins.";
const LONGEST_PURPOSE: usize = 90;
const MORE: &str = r#"modules_list {"kind": "effect"} gives that kind's modules with their params; {"ids": ["effect.color"]} gives just those, whole (a plugin with what it contributes)."#;
/// What the index leaves out of a plugin: they come with its kind or its id.
const DETAILS: [&str; 5] = [
    "contributes",
    "capabilities",
    "version",
    "generators",
    "description",
];

pub async fn list(call: Call) -> ToolAnswer {
    let Some(host) = &call.caller.hosts().workshop else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let kind = arguments::text(&call.arguments, "kind").map(str::to_owned);
    let modules = match host.modules(Edit::of(&call.view), kind.clone()).await {
        Ok(modules) => modules,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    let ids = arguments::texts(&call.arguments, "ids").unwrap_or_default();
    if !ids.is_empty() {
        return picked(modules, &ids);
    }
    match kind.as_deref() {
        None => {
            let mut index = index(&modules);
            index["keys"] = keys(&call).await;
            ToolAnswer::value(&index)
        }
        Some("generator") => {
            ToolAnswer::value(&json!({ "modules": modules, "keys": keys(&call).await }))
        }
        Some(_) => ToolAnswer::value(&modules.into()),
    }
}

fn picked(modules: Vec<Value>, ids: &[String]) -> ToolAnswer {
    let is_asked = |module: &Value| ids.iter().any(|id| module["id"] == **id);
    let found: Vec<_> = modules.into_iter().filter(is_asked).collect();
    let is_missing = |id: &&String| !found.iter().any(|module| module["id"] == ***id);
    let missing: Vec<_> = ids.iter().filter(is_missing).collect();
    if missing.is_empty() {
        return ToolAnswer::value(&found.into());
    }
    let answer = json!({
        "modules": found,
        "unknown": missing,
        "note": "modules_list without arguments lists every id.",
    });
    match found.is_empty() {
        true => ToolAnswer::refused_with(&answer),
        false => ToolAnswer::value(&answer),
    }
}

/// Which services have a key of the user.
async fn keys(call: &Call) -> Value {
    let Some(host) = &call.caller.hosts().generators else {
        return json!({});
    };
    let known = host.keys().await.unwrap_or_default();
    let known = known
        .into_iter()
        .map(|(service, is_set)| (service, is_set.into()));
    Value::Object(known.collect())
}

/// Every id with what it is for, by kind.
fn index(modules: &[Value]) -> Value {
    let mut by_kind = Map::new();
    let mut plugins = Vec::new();
    for module in modules {
        if module["plugin"] == true || is_truthy(&module["skipped"]) {
            plugins.push(plugin_in_short(module));
            continue;
        }
        let word = |key: &str| module[key].as_str().filter(|text| !text.is_empty());
        let id = word("id").unwrap_or_default();
        let what = word("description").or(word("name")).unwrap_or(id);
        let mut line = purpose(what);
        if module["showsInPreview"] == false {
            line += " (not drawn in the preview)";
        }
        match word("source") {
            Some("project") => line += " (a shader effect from this project)",
            Some("plugin") => line += " (a shader effect from a plugin)",
            _ => {}
        }
        let kind = word("kind").unwrap_or("other").to_owned();
        let of_kind = by_kind.entry(kind).or_insert_with(|| json!({}));
        of_kind[id] = line.into();
    }
    let mut index = json!({ "modules": by_kind });
    if !plugins.is_empty() {
        index["plugins"] = plugins.into();
    }
    index["next"] = MORE.into();
    index
}

fn plugin_in_short(plugin: &Value) -> Value {
    let fields = plugin.as_object().into_iter().flatten();
    let fields = fields.filter(|(key, _)| !DETAILS.contains(&key.as_str()));
    let mut short: Map<_, _> = fields
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let about = plugin["description"].as_str().unwrap_or_default();
    if !about.is_empty() {
        short.insert("description".to_owned(), purpose(about).into());
    }
    Value::Object(short)
}

/// The first clause of a description.
fn purpose(text: &str) -> String {
    let ends = |(at, found): (usize, char)| {
        let is_followed = text[at + found.len_utf8()..].starts_with(char::is_whitespace);
        (matches!(found, '.' | ';' | ':') && is_followed).then_some(at)
    };
    let end = text.char_indices().find_map(ends).unwrap_or(text.len());
    let first = text[..end].trim_end_matches('.');
    if utf16_len(first) <= LONGEST_PURPOSE {
        return first.to_owned();
    }
    let short = head(first, LONGEST_PURPOSE - 2);
    let whole_words = short.rfind(char::is_whitespace).unwrap_or(short.len());
    format!("{}…", &short[..whole_words])
}

pub async fn write_shader(call: Call) -> ToolAnswer {
    let Some(host) = &call.caller.hosts().workshop else {
        return ToolAnswer::refused(NOT_HERE);
    };
    match host.write_shader(call.view.folder, call.arguments).await {
        Ok(written) => shader_written(written),
        Err(refusal) => ToolAnswer::refused_with(&json!({ "refused": refusal.message })),
    }
}

fn shader_written(written: WrittenShader) -> ToolAnswer {
    let id = &written.def.id;
    let params = written.def.params.iter().map(|param| param["key"].clone());
    let mut answer = json!({ "ok": true, "id": id, "file": written.file });
    if written.has_replaced {
        answer["replaced"] = "It replaced the earlier file of that name; clips that have the effect keep the copy they carry until you apply it again.".into();
    }
    answer["params"] = params.collect();
    if let Some(note) = written.note {
        answer["note"] = note.into();
    }
    answer["next"] = format!(
        r#"Apply it with timeline_edit: update_item set effects [...the clip's other effects, {{"module":"effect.shader","params":{{"shader":"{id}","values":{{}}}}}}] (Uncut fills in the code; one shader per clip). Then look with render_frames."#
    )
    .into();
    let mut answer = ToolAnswer::value(&answer);
    answer.parts.extend(written.sample.map(ToolPart::Picture));
    answer
}

/// A tool that isn't Uncut's own. None when no plugin has it.
pub async fn of_plugin(name: &str, call: Call) -> Option<ToolAnswer> {
    let host = call.caller.hosts().workshop.clone()?;
    let asked = PluginCall {
        tool: name.to_owned(),
        arguments: call.arguments,
        folder: call.view.folder,
        opening: call.view.opening,
        turn: call.caller.turn().to_string(),
        work: call.caller.work().clone(),
    };
    let caller = call.caller.clone();
    let answering = async move {
        let answered = host.call_plugin(asked).await?;
        if let Some(edit) = answered.as_ref().and_then(edit_of) {
            caller.note_edit(edit, true).await;
        }
        Ok::<_, Refusal>(answered)
    };
    let answered = match call.caller.to_the_end(answering).await {
        Some(Ok(answered)) => answered?,
        Some(Err(refusal)) => return Some(ToolAnswer::refused(refusal.message)),
        None => return Some(ToolAnswer::refused("Uncut is closing.")),
    };
    let parts = answered.said.into_iter().map(|said| match said {
        PluginSaid::Text(text) => ToolPart::Text(text),
        PluginSaid::Picture { kind, data } => ToolPart::Encoded { kind, data },
    });
    let mut answer = ToolAnswer {
        parts: parts.collect(),
        is_error: answered.is_error,
    };
    match answered.recorded {
        Some(Ok(recorded)) => answer.parts.push(ToolPart::Text(recorded.note.to_string())),
        Some(Err(why)) => {
            answer.parts.push(ToolPart::Text(why));
            answer.is_error = true;
        }
        None => {}
    }
    Some(answer)
}

fn edit_of(answered: &PluginAnswered) -> Option<TurnEdit> {
    let recorded = answered.recorded.as_ref()?.as_ref().ok()?;
    Some(TurnEdit {
        revision: recorded.revision?,
        summary: recorded.summary.clone(),
        lines: vec![recorded.summary.clone()],
        at: None,
        media: recorded.added.clone().map(|id| vec![id]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_purpose_is_the_first_clause() {
        assert_eq!(purpose("Fades in: slowly."), "Fades in");
        assert_eq!(purpose("Version 1.5 of it. More."), "Version 1.5 of it");
        assert_eq!(purpose("Ends here."), "Ends here");
        let long = "word ".repeat(30);
        let short = purpose(&long);
        assert!(
            short.ends_with("word…") && short.chars().count() <= 90,
            "{short}"
        );
    }

    #[test]
    fn the_index_keeps_plugins_apart() {
        let modules = [
            json!({ "id": "move.fade", "kind": "move", "name": "Fade", "showsInPreview": true }),
            json!({ "id": "effect.blur", "kind": "effect", "name": "Blur", "description": "Blurs. Much.", "showsInPreview": false }),
            json!({ "id": "acme", "kind": "generator", "plugin": true, "version": "1", "description": "Makes. All." }),
        ];
        let index = index(&modules);
        assert_eq!(index["modules"]["move"]["move.fade"], "Fade");
        let blur = &index["modules"]["effect"]["effect.blur"];
        assert_eq!(blur, "Blurs (not drawn in the preview)");
        let plugins =
            json!([{ "id": "acme", "kind": "generator", "plugin": true, "description": "Makes" }]);
        assert_eq!(index["plugins"], plugins);
    }
}
