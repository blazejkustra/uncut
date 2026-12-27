//! The answers to editing sessions.

mod plain;

use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use uncut_compat::json;
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Modules, Problem, Project, validate_project};
use uncut_store::EditingSession;
use uncut_store::history::{AgentChange, DEFAULT_AGENT_ID, History};
use uncut_store::session::{AgentEdit, Edit, EditRefusal, SessionError, Snapshot};

use crate::{frames, sounds};

/// `edit.session`: the session of the app, with its history in memory. It opens valid projects only,
/// so a project that isn't one gets plain edits until an edit puts it right.
pub fn session(modules: &Arc<Modules>, input: &Value, project: &Value) -> Result<Value> {
    let Some(project) = valid_project(modules, project) else {
        return plain_session(modules, input, project);
    };
    let mut history = History::in_memory();
    name_agents(&mut history, input)?;
    let mut session = EditingSession::without_folder(Arc::clone(modules), project, history);
    answer_steps(input, |step| answer(&mut session, step))
}

/// `apply.session`: the ops alone, without the items that follow them.
pub fn plain_session(modules: &Arc<Modules>, input: &Value, project: &Value) -> Result<Value> {
    let mut session = plain::Session::new(modules, project);
    answer_steps(input, |step| session.answer(step))
}

fn valid_project(modules: &Modules, project: &Value) -> Option<Arc<Project>> {
    let read = Project::from_value(project.clone()).ok()?;
    let problems = validate_project(project, modules);
    problems.is_empty().then(|| Arc::new(read))
}

fn answer_steps(input: &Value, answer: impl FnMut(&Value) -> Result<Value>) -> Result<Value> {
    let steps = input["steps"].as_array().context("steps is a list")?;
    let answers: Value = steps.iter().map(answer).collect::<Result<_>>()?;
    Ok(json!({ "steps": answers }))
}

/// A turn belongs to the agent that first used it, which the server says when the turn starts.
fn name_agents(history: &mut History, input: &Value) -> Result<()> {
    if let Some(agents) = input.get("agents") {
        history.save_agent_list(&json::stringify(agents))?;
    }
    let steps = input["steps"].as_array().into_iter().flatten();
    let mut owners = IndexMap::new();
    for agent in steps.filter_map(|step| step.get("agent")) {
        let owner = agent.get("agentId").and_then(Value::as_str);
        let owner = owner.unwrap_or(DEFAULT_AGENT_ID);
        owners.entry(text(agent, "turnId")?).or_insert(owner);
    }
    let mut turns: IndexMap<&str, Vec<String>> = IndexMap::new();
    for (turn, owner) in owners {
        turns.entry(owner).or_default().push(turn.to_owned());
    }
    for (agent, turns) in turns {
        history.save_agent(&AgentChange {
            turn_ids: Some(turns),
            ..AgentChange::new(agent)
        })?;
    }
    Ok(())
}

fn text<'a>(object: &'a Value, key: &str) -> Result<&'a str> {
    let text = object.get(key).and_then(Value::as_str);
    text.with_context(|| format!("{key} is a text"))
}

fn answer(session: &mut EditingSession<History>, step: &Value) -> Result<Value> {
    let before = Arc::clone(session.project());
    let turn = || Ok::<_, anyhow::Error>((text(step, "turnId")?, text(step, "label")?));
    let done = match text(step, "do")? {
        "look" => return look(&before.to_value(), step),
        "edit" => session.edit(&edit(step)?),
        "convertLinks" => session.convert_links(),
        "undo" => session.undo().map_err(SessionError::from),
        "redo" => session.redo().map_err(SessionError::from),
        "undoTurn" => {
            let (turn_id, label) = turn()?;
            session.undo_turn(turn_id, label)
        }
        "redoTurn" => {
            let (turn_id, label) = turn()?;
            session.redo_turn(turn_id, label)
        }
        other => bail!("no such step: {other}"),
    };
    match done {
        Ok(snapshot) => Ok(state(&before.to_value(), &snapshot)),
        Err(SessionError::Refused(refusal)) => Ok(refused(&refusal)),
        Err(SessionError::Project(error)) => Err(anyhow!(error)),
    }
}

fn edit(step: &Value) -> Result<Edit> {
    let agent = step.get("agent").map(|agent| {
        Ok::<_, anyhow::Error>(AgentEdit {
            is_dry_run: step.get("dryRun") == Some(&Value::Bool(true)),
            ..AgentEdit::new(text(agent, "turnId")?)
        })
    });
    Ok(Edit {
        base_revision: step.get("baseRevision").and_then(Value::as_i64),
        summary: step
            .get("summary")
            .and_then(Value::as_str)
            .map(str::to_owned),
        agent: agent.transpose()?,
        ..Edit::new(step["ops"].clone())
    })
}

fn state(before: &Value, now: &Snapshot) -> Value {
    json!({ "ok": {
        "revision": now.revision,
        "canUndo": now.can_undo,
        "canRedo": now.can_redo,
        "patch": Patch::between(before, &now.project.to_value()).to_value(),
    } })
}

fn refused(refused: &EditRefusal) -> Value {
    json!({ "refused": refusal(refused) })
}

pub fn refusal(refusal: &EditRefusal) -> Value {
    let details: Value = refusal.problems.iter().map(Problem::to_value).collect();
    json!({
        "kind": refusal.kind.as_str(),
        "message": refusal.message,
        "details": details,
    })
}

/// A `native` look leaves out what sounds.
fn look(project: &Value, step: &Value) -> Result<Value> {
    let at = &step["frames"];
    let mut looks = Map::new();
    looks.insert("layout".to_owned(), frames::layout(project)?);
    looks.insert("visualsAt".to_owned(), frames::visuals_at(project, at)?);
    if step.get("native") != Some(&Value::Bool(true)) {
        let heard = sounds::audible_at(project, at, None)?;
        looks.insert("audibleAt".to_owned(), heard);
    }
    Ok(Value::Object(looks))
}
