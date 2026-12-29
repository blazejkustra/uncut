use std::sync::{Arc, LazyLock};

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::pattern::{self, Regex};
use uncut_model::{JsonField, Object, Project};

use super::edit::{CaptionsEdit, CardBreak, WordFix};
use crate::plan::Desk;
use crate::plan::agent::project_after;

const EDIT_CAPTIONS: &str = "edit_captions";
const FIELDS: [&str; 8] = [
    "op",
    "item",
    "words",
    "breaks",
    "mode",
    "lines",
    "hideFillers",
    "cover",
];

static WORD_ID: LazyLock<Regex> =
    LazyLock::new(|| pattern::compile(r"^w?[0-9]+$").expect("a fixed pattern compiles"));

/// Plain ops for `edit_captions`, each planned on the project as the ops before it leave it. Others
/// are left as they are.
pub fn expand_captions(project: &Arc<Project>, ops: &[Value]) -> Result<Vec<Value>, String> {
    let mut expanded = Vec::with_capacity(ops.len());
    for (index, op) in ops.iter().enumerate() {
        let fields = op
            .as_object()
            .filter(|op| op.get("op") == Some(&EDIT_CAPTIONS.into()));
        let Some(fields) = fields else {
            expanded.push(op.clone());
            continue;
        };
        let refused = |why: String| format!("ops[{index}] (edit_captions): {why}");
        let (item, edit) = read_edit(fields).map_err(refused)?;
        let desk = Desk::new(project_after(project, &expanded));
        let plan = desk.edit_captions(&item, &edit).map_err(refused)?;
        expanded.extend(plan.ops.iter().map(JsonField::to_value));
    }
    Ok(expanded)
}

fn read_edit(op: &Object) -> Result<(String, CaptionsEdit), String> {
    let unknown = op.keys().filter(|key| !FIELDS.contains(&key.as_str()));
    let unknown: Vec<_> = unknown.map(String::as_str).collect();
    if !unknown.is_empty() {
        return Err(format!("unknown field {}.", unknown.join(", ")));
    }
    let item = op.get("item").and_then(Value::as_str);
    let item = item.ok_or("item must be the captions item's id.")?;
    let words = read_list(op.get("words"), read_fix)?;
    let words = words.ok_or(r#"words must be a list like [{"word":"w12","text":"Argent"}]."#)?;
    let breaks = read_list(op.get("breaks"), read_break)?;
    let breaks = breaks.ok_or(r#"breaks must be a list like [{"word":"w20"}]."#)?;
    let lines = op.get("lines").map(|lines| lines.as_object().cloned());
    let lines = lines
        .map(|lines| {
            lines
                .ok_or("lines must be an object (maxChars, maxLines, maxSeconds, maxWords, pause).")
        })
        .transpose()?;
    let hide_fillers = op.get("hideFillers").map(Value::as_bool);
    let hide_fillers = hide_fillers
        .map(|hide| hide.ok_or("hideFillers must be true or false."))
        .transpose()?;
    let mode = op.get("mode");
    let edit = CaptionsEdit {
        words,
        breaks,
        mode: mode.map(|mode| mode.as_str().unwrap_or_default().to_owned()),
        lines,
        hide_fillers,
        cover: op.get("cover") == Some(&Value::Bool(true)),
    };
    Ok((item.to_owned(), edit))
}

/// The entries of a list that may be missing. None for what isn't a list with something in it.
fn read_list<T>(
    list: Option<&Value>,
    read: impl Fn(&Value) -> Result<T, String>,
) -> Result<Option<Vec<T>>, String> {
    let Some(list) = list else {
        return Ok(Some(Vec::new()));
    };
    let list = list.as_array().filter(|list| !list.is_empty());
    list.map(|list| list.iter().map(read).collect()).transpose()
}

fn read_fix(entry: &Value) -> Result<WordFix, String> {
    let text = match entry.get("text") {
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(Value::Null) => Some(None),
        _ => None,
    };
    let word = word_index(entry.get("word")).zip(text);
    word.map(|(index, text)| WordFix { index, text })
        .ok_or_else(|| {
            format!(
                "each words entry needs word (\"w12\") and text (a string, \"\" to hide it, null \
                 for the transcript's); got {}.",
                json::stringify(entry)
            )
        })
}

fn read_break(entry: &Value) -> Result<CardBreak, String> {
    let on = match entry.get("on") {
        None => Some(true),
        Some(on) => on.as_bool(),
    };
    let word = word_index(entry.get("word")).zip(on);
    word.map(|(index, on)| CardBreak { index, on })
        .ok_or_else(|| {
            format!(
                "each breaks entry needs word (\"w20\") and optionally on (true or false); got {}.",
                json::stringify(entry)
            )
        })
}

/// A word by its number, or as `w12`.
fn word_index(word: Option<&Value>) -> Option<f64> {
    match word? {
        Value::String(id) if WORD_ID.is_match(id) => id.trim_start_matches('w').parse().ok(),
        number => {
            let number = number.as_f64()?;
            (number.fract() == 0.0 && number >= 0.0).then_some(number)
        }
    }
}
