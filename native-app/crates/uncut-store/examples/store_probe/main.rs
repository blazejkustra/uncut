//! The Rust side of `judge/ts/store-check.ts`: reads one JSON request per line, answers each with
//! one line.

mod session;

use std::error::Error;
use std::fs;
use std::io::{BufRead, Write, stdin, stdout};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use uncut_compat::json::{self, Object};
use uncut_model::{Canvas, JsonField, Modules, Op, Problem, Project};
use uncut_store::history::{AgentChange, AgentField, Author, Cursor, NewRow, RowKind, TurnRecord};
use uncut_store::{
    EditingSession, NewProject, OpenProject, PluginApproval, ProjectError, Projects, Recents,
    Settings,
};

type Answer = Result<Value, Box<dyn Error>>;

struct Probe {
    projects: Projects,
    open: Option<OpenProject>,
    session: Option<EditingSession>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [modules, data_folder] = arguments.as_slice() else {
        return Err("store_probe <modules> <data folder>".into());
    };
    let modules = Arc::new(Modules::load(Path::new(modules))?);
    let mut probe = Probe {
        projects: Projects::new(modules, Recents::in_folder(Path::new(data_folder))),
        open: None,
        session: None,
    };
    for line in stdin().lock().lines() {
        let request = json::parse(&line?)?;
        let answer = probe.answer(&request, Path::new(data_folder));
        let answer = answer.unwrap_or_else(|error| match error.downcast::<ProjectError>() {
            Ok(error) => refusal(&error),
            Err(error) => json!({"crash": error.to_string()}),
        });
        writeln!(stdout(), "{}", json::stringify(&answer))?;
    }
    Ok(())
}

impl Probe {
    fn answer(&mut self, request: &Value, data_folder: &Path) -> Answer {
        match text(request, "do") {
            "create" => {
                let mut new = NewProject::new(text(request, "parent"), text(request, "name"));
                new.canvas = Canvas::from_value(request["canvas"].clone())?;
                self.open = Some(self.projects.create(&new)?);
                self.state()
            }
            "open" => {
                let folder = Path::new(text(request, "folder"));
                self.open = Some(self.projects.open(folder)?);
                self.state()
            }
            "edit" => {
                let open = self.open.take().ok_or("nothing is open")?;
                self.session = Some(EditingSession::new(open));
                Ok(Value::Null)
            }
            "step" => {
                let session = self.session.as_mut().ok_or("nothing is being edited")?;
                session::answer(session, &request["step"])
            }
            "close" => {
                self.session = None;
                self.open = None;
                Ok(Value::Null)
            }
            "write" => {
                let file = Path::new(text(request, "file"));
                fs::create_dir_all(file.parent().ok_or("no folder")?)?;
                fs::write(file, text(request, "text"))?;
                Ok(Value::Null)
            }
            "reload" => {
                self.project()?.reload()?;
                self.state()
            }
            "save" => {
                let project = Project::from_value(request["project"].clone())?;
                let row = new_row(&request["row"])?;
                let cursor = Cursor {
                    past: revisions(&request["cursor"]["past"]),
                    future: revisions(&request["cursor"]["future"]),
                };
                self.project()?.save(Arc::new(project), &row, cursor)?;
                self.state()
            }
            "agents" => {
                let list = text(request, "list");
                self.project()?.history_mut().save_agent_list(list)?;
                Ok(Value::Null)
            }
            "agent" => {
                let change = agent_change(&request["change"]);
                self.project()?.history_mut().save_agent(&change)?;
                Ok(Value::Null)
            }
            "current" => Ok(current(self.project()?)),
            "summary" => summary(self.project()?),
            "time" => self.time(request),
            "share" => share(
                data_folder,
                text(request, "label"),
                request["count"].as_i64(),
            ),
            other => Err(format!("no request {other}").into()),
        }
    }

    fn project(&mut self) -> Result<&mut OpenProject, Box<dyn Error>> {
        let edited = self.session.as_mut().map(EditingSession::storage_mut);
        let open = edited.or(self.open.as_mut());
        open.ok_or_else(|| "nothing is open".into())
    }

    fn state(&mut self) -> Answer {
        Ok(state(self.project()?))
    }

    fn time(&mut self, request: &Value) -> Answer {
        let folder = Path::new(text(request, "folder"));
        let mut times = Vec::new();
        for _ in 0..request["count"].as_i64().unwrap_or(1) {
            self.open = None;
            let started = Instant::now();
            self.open = Some(self.projects.open(folder)?);
            times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        let rows = self.project()?.history().len();
        self.open = None;
        Ok(json!({"rows": rows, "median": times[times.len() / 2], "worst": times.last()}))
    }
}

fn refusal(error: &ProjectError) -> Value {
    json!({"refused": {
        "reason": error.reason.as_str(),
        "message": error.message,
        "details": error.details.iter().map(Problem::to_value).collect::<Value>(),
        "holder": error.holder,
    }})
}

fn state(open: &OpenProject) -> Value {
    json!({
        "revision": open.revision(),
        "canUndo": !open.cursor().past.is_empty(),
        "canRedo": !open.cursor().future.is_empty(),
        "undoStop": open.undo_stop(),
        "problem": open.history().problem(),
        "loaded": open.loaded().to_string(),
    })
}

/// What the next edit needs. Unlike `summary` it asks the history for no states, which would keep them.
fn current(open: &OpenProject) -> Value {
    json!({
        "revision": open.revision(),
        "past": open.cursor().past,
        "project": json::stringify(&open.project().to_value()),
    })
}

fn summary(open: &mut OpenProject) -> Answer {
    let (entries, total) = open.history_entries(200);
    let listed: Vec<_> = open.history_entries(usize::MAX).0;
    let cursor = open.cursor().clone();
    let revisions = listed
        .iter()
        .map(|entry| entry.row.revision)
        .chain(cursor.past.iter().copied())
        .chain(cursor.future.iter().copied())
        .chain([open.revision()]);
    let mut states = Object::new();
    for revision in revisions {
        let state = match open.history_mut().state_at(revision) {
            Ok(state) => json::stringify(&state),
            Err(error) => error.to_string(),
        };
        json::insert(&mut states, &revision.to_string(), state.into());
    }
    let mut summary = state(open);
    summary["past"] = cursor.past.into();
    summary["future"] = cursor.future.into();
    summary["total"] = total.into();
    summary["states"] = states.into();
    summary["project"] = json::stringify(&open.project().to_value()).into();
    summary["initial"] = json::stringify(&open.initial().to_value()).into();
    summary["entries"] = entries
        .iter()
        .map(|entry| {
            let row = &entry.row;
            json!({
                "revision": row.revision,
                "at": row.at,
                "kind": row.kind.as_str(),
                "author": row.author.as_str(),
                "turnId": row.turn_id,
                "label": row.label,
                "lines": row.lines,
                "current": entry.is_current,
            })
        })
        .collect();
    summary["log"] = open
        .log()
        .iter()
        .map(|edit| {
            json!({
                "revision": edit.revision,
                "at": edit.at,
                "agentId": edit.agent_id,
                "ops": edit.ops.to_value(),
                "turnId": edit.turn_id,
                "summary": edit.summary,
            })
        })
        .collect();
    Ok(summary)
}

/// Writes to the files that every running Uncut shares, as another one does at the same time.
fn share(data_folder: &Path, label: &str, count: Option<i64>) -> Answer {
    let settings = Settings::in_folder(data_folder);
    let recents = Recents::in_folder(data_folder);
    for index in 0..count.unwrap_or(1) {
        let id = format!("{label}-{index}");
        recents.touch(Path::new(&format!("/nowhere/{id}.uncut")), &id);
        let approval = PluginApproval {
            dir: format!("/plugins/{id}"),
            version: "1.0.0".to_string(),
            command: "node".to_string(),
            args: Vec::new(),
            capabilities: Vec::new(),
            skills: None,
            approved_at: "2026-01-01T00:00:00.000Z".to_string(),
        };
        settings.set_plugin_approval(&id, Some(&approval))?;
    }
    Ok(Value::Null)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn optional_text(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_string)
}

fn texts(value: &Value) -> Vec<String> {
    let values = value.as_array().into_iter().flatten();
    values
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect()
}

fn revisions(value: &Value) -> Vec<i64> {
    let values = value.as_array().into_iter().flatten();
    values.filter_map(Value::as_i64).collect()
}

fn new_row(row: &Value) -> Result<NewRow, Box<dyn Error>> {
    let kind = RowKind::parse(text(row, "kind")).ok_or("unknown kind")?;
    let author = Author::parse(text(row, "author")).ok_or("unknown author")?;
    let revision = row["revision"].as_i64().ok_or("no revision")?;
    let ops = row.get("ops").cloned().map(Vec::<Op>::from_value);
    Ok(NewRow {
        at: optional_text(row, "at"),
        lines: texts(&row["lines"]),
        turn_id: optional_text(row, "turnId"),
        summary: optional_text(row, "summary"),
        ops: ops.transpose()?,
        undo_turn: optional_text(row, "undoTurn"),
        target: row["target"].as_i64(),
        ..NewRow::new(revision, kind, author, text(row, "label"))
    })
}

fn agent_change(change: &Value) -> AgentChange {
    let names = [
        ("sessionId", AgentField::SessionId),
        ("pendingNote", AgentField::PendingNote),
        ("threadStart", AgentField::ThreadStart),
        ("sessionDir", AgentField::SessionFolder),
        ("context", AgentField::Context),
    ];
    let mut result = AgentChange::new(text(change, "agentId"));
    result.fields = names
        .into_iter()
        .filter(|(name, _)| change.get(name).is_some())
        .map(|(name, field)| (field, optional_text(change, name)))
        .collect();
    result.turn_ids = change.get("turnIds").map(texts);
    result.turns = change["turns"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|turn| TurnRecord {
            id: text(turn, "id").to_string(),
            prompt: text(turn, "prompt").to_string(),
            status: text(turn, "status").to_string(),
            started_at: text(turn, "startedAt").to_string(),
            finished_at: optional_text(turn, "finishedAt"),
            start_revision: turn["startRevision"].as_i64(),
            end_revision: turn["endRevision"].as_i64(),
            data: turn["data"].clone(),
        })
        .collect();
    result
}
