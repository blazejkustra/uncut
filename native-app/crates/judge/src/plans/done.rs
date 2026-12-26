use std::sync::Arc;

use anyhow::{Result, anyhow, ensure};
use serde_json::{Map, Value, json};
use uncut_compat::json;
use uncut_core::plan::Plan;
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Op, Project};
use uncut_store::EditingSession;
use uncut_store::history::History;
use uncut_store::session::{AgentEdit, Edit, SessionError};

use super::input::Gesture;
use crate::edits::refusal;

/// A plan with its ops, the order of the keys in them, and what the editing session makes of it.
pub fn plan(gesture: &Gesture, plan: &Plan, mut fields: Map<String, Value>) -> Result<Value> {
    fields.insert("summary".to_owned(), plan.summary.as_str().into());
    let ops: Vec<Value> = plan.ops.iter().map(JsonField::to_value).collect();
    if !ops.is_empty() {
        fields.insert("order".to_owned(), order(&ops));
        fields.insert("done".to_owned(), by_hand(gesture, &plan.ops)?);
    }
    fields.insert("ops".to_owned(), ops.into());
    Ok(Value::Object(fields))
}

/// Keys in the order they are written: "item(id,type,transform(x,y))".
pub fn order(ops: &[Value]) -> Value {
    let nested = |op: &Value| -> Value {
        let fields = op.as_object().into_iter().flatten();
        let nested = fields.filter(|(_, value)| value.is_object() || value.is_array());
        nested
            .map(|(key, value)| format!("{key}{}", key_order(value)))
            .collect()
    };
    ops.iter().map(nested).collect()
}

fn key_order(value: &Value) -> String {
    match value {
        Value::Array(list) => {
            let entries: Vec<_> = list.iter().map(key_order).collect();
            format!("[{}]", entries.join(","))
        }
        Value::Object(fields) => {
            let fields = fields.iter();
            let fields: Vec<_> = fields
                .map(|(key, value)| format!("{key}{}", key_order(value)))
                .collect();
            format!("({})", fields.join(","))
        }
        _ => String::new(),
    }
}

/// What the window's draft says, and what the server makes of the edit.
fn by_hand(gesture: &Gesture, ops: &[Op]) -> Result<Value> {
    let preview = gesture.desk.preview(ops);
    let sent: Value = ops.iter().map(JsonField::to_value).collect();
    let (mut done, after) = session(gesture, Edit::new(sent))?;
    match (preview, after) {
        (Ok(preview), Some(after)) => ensure!(
            text(&preview.project) == text(&after),
            "the preview shows another project than the edit makes"
        ),
        (Ok(_), None) => {}
        (Err(problem), _) => done["draft"] = problem.into(),
    }
    Ok(done)
}

/// What the server makes of the ops of an agent.
pub fn by_agent(gesture: &Gesture, ops: &[Value]) -> Result<Value> {
    let edit = Edit {
        agent: Some(AgentEdit::new("turn-1")),
        ..Edit::new(ops.into())
    };
    Ok(session(gesture, edit)?.0)
}

fn text(project: &Project) -> String {
    json::stringify(&project.to_value())
}

fn session(gesture: &Gesture, edit: Edit) -> Result<(Value, Option<Arc<Project>>)> {
    let before = Arc::clone(gesture.desk.project());
    let modules = Arc::clone(gesture.modules);
    let mut session =
        EditingSession::without_folder(modules, Arc::clone(&before), History::in_memory());
    let after = match session.edit(&edit) {
        Ok(snapshot) => snapshot.project,
        Err(SessionError::Refused(refused)) => {
            return Ok((json!({ "refusal": refusal(&refused) }), None));
        }
        Err(SessionError::Project(error)) => return Err(anyhow!(error)),
    };
    let patch = Patch::between(&before.to_value(), &after.to_value()).to_value();
    session.undo()?;
    ensure!(
        text(session.project()) == text(&before),
        "undo doesn't give back the project"
    );
    Ok((json!({ "patch": patch }), Some(after)))
}
