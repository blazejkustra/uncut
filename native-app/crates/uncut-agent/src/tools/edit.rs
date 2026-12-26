//! `timeline_edit`: ops of the agent, planned and made as one edit of its turn.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json::{is_truthy, number};
use uncut_compat::text::{trim, utf16_len};
use uncut_core::arrange::{link_lines, with_links};
use uncut_core::plan::agent::{expand_ops, project_diff, refusal_fixes, shape_hint, unknown_op};
use uncut_core::plan::{PluginLooks, retime_notes, with_graphic_retime};
use uncut_model::{JsonField, Op, Project};
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;
use uncut_store::session::{AgentEdit, Edit, SessionError};

use super::gate::in_words;
use super::outline::{end_of, seconds};
use super::{Arguments, Call, ToolAnswer};
use crate::js::head;
use crate::notes::{Reader, note_since};

/// The words of an op in a dry run.
const LONGEST_LINE: usize = 200;
const MOST_FIXES: usize = 6;
const CHANGED: &str = "The user or another agent changed the project since your read: userChanges shows what. Keep their changes.";

#[derive(Debug)]
pub(crate) struct EditAsked {
    ops: Vec<Value>,
    base_revision: i64,
    summary: String,
    is_dry_run: bool,
}

/// Whose edit it is.
pub(crate) struct Editor {
    pub turn: String,
    pub reader: Reader,
    /// The agent was given the revision it edits from.
    pub knows_base: bool,
}

/// What came of it.
#[derive(Debug, Default)]
pub(crate) struct Edited {
    pub answer: ToolAnswer,
    /// The answer shows the agent the project at this revision.
    pub given: Option<i64>,
    pub edit: Option<TurnEdit>,
    pub added_tracks: Vec<String>,
}

pub async fn edit(call: Call) -> ToolAnswer {
    match EditAsked::of(&call.arguments) {
        Ok(asked) => call.caller.edit(asked).await,
        Err(problem) => ToolAnswer::refused(problem),
    }
}

impl EditAsked {
    fn of(arguments: &Arguments) -> Result<Self, &'static str> {
        let base_revision = arguments.get("baseRevision").and_then(Value::as_i64);
        let base_revision =
            base_revision.ok_or("Pass baseRevision: the revision from your last project_read.")?;
        let ops = arguments.get("ops").and_then(Value::as_array);
        let ops = ops.ok_or("ops must be a list of edit ops.")?;
        let summary = arguments
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Ok(Self {
            ops: ops.clone(),
            base_revision,
            summary: match trim(summary) {
                "" => "Edited the timeline".to_string(),
                summary => summary.to_string(),
            },
            is_dry_run: arguments.get("dryRun") == Some(&Value::Bool(true)),
        })
    }

    pub(crate) fn base_revision(&self) -> i64 {
        self.base_revision
    }

    /// Runs where the project is edited, so it is planned on the project it changes.
    pub(crate) fn make(&self, session: &mut EditingSession, by: &Editor) -> Edited {
        let before = Arc::clone(session.project());
        let planned = match plan(&before, &self.ops) {
            Ok(planned) => planned,
            Err(problem) => return refused_early(&problem, session.revision()),
        };
        if !by.knows_base {
            return unknown_base(self.base_revision, session.revision());
        }
        let edit = Edit {
            base_revision: Some(self.base_revision),
            summary: Some(self.summary.clone()),
            agent: Some(AgentEdit {
                is_dry_run: self.is_dry_run,
                ..AgentEdit::new(&by.turn)
            }),
            ..Edit::new(Value::Array(planned.ops.clone()))
        };
        match session.edit(&edit) {
            Err(error) => self.refused(session, by, &before, &planned, &error),
            Ok(after) if self.is_dry_run => {
                self.tried(&before, &after.project, session.revision(), &planned)
            }
            Ok(after) => self.made(session, by, &after.project, after.revision, planned),
        }
    }

    fn refused(
        &self,
        session: &mut EditingSession,
        by: &Editor,
        before: &Arc<Project>,
        planned: &Planned,
        error: &SessionError,
    ) -> Edited {
        let problems = match error {
            SessionError::Refused(refusal) => refusal.problems.as_slice(),
            SessionError::Project(_) => &[],
        };
        let fixed = refusal_fixes(before, &planned.ops, problems);
        let mut fixes: Vec<&str> = Vec::new();
        for fix in fixed.iter().filter_map(|problem| problem.fix.as_deref()) {
            if !fix.is_empty() && !fixes.contains(&fix) {
                fixes.push(fix);
            }
        }
        let of_shape = fixed.iter().map(|problem| &problem.problem);
        let of_shape = of_shape.filter(|problem| matches!(problem.code, "schema" | "unknown-op"));
        let shapes = shape_hint(of_shape.map(|problem| &*problem.message));
        let note = note_since(session, self.base_revision, &by.reader);
        let revision = session.revision();
        let mut answer = json!({});
        if self.is_dry_run {
            answer["dryRun"] = true.into();
        }
        answer["refused"] = error.to_string().into();
        answer["details"] = fixed.iter().map(|problem| problem.to_value()).collect();
        fixes.truncate(MOST_FIXES);
        put(&mut answer, "fix", fixes.join(" ").into());
        put(&mut answer, "shapes", shapes.into());
        answer["revision"] = revision.into();
        put(&mut answer, "userChanges", note.text.into());
        Edited {
            answer: ToolAnswer::refused_with(&answer),
            given: note.shows_all.then_some(revision),
            ..Edited::default()
        }
    }

    /// What a dry run would have done.
    fn tried(&self, before: &Project, after: &Project, revision: i64, planned: &Planned) -> Edited {
        let shortened = |line: String| match utf16_len(&line) > LONGEST_LINE {
            true => head(&line, LONGEST_LINE - 1) + "…",
            false => line,
        };
        let lines = planned.ops.iter().map(|op| shortened(in_words(op, after)));
        let mut answer = json!({
            "dryRun": true,
            "ok": true,
            "revision": revision,
            "lines": lines.collect::<Vec<_>>(),
            "diff": project_diff(before, after),
        });
        planned.add_notes(&mut answer);
        add_length(&mut answer, after);
        answer["note"] = "Nothing changed. Send the same edit without dryRun to make it.".into();
        Edited {
            answer: ToolAnswer::value(&answer),
            ..Edited::default()
        }
    }

    /// The agent edits on from its own edit, unless others changed something it wasn't told.
    fn made(
        &self,
        session: &mut EditingSession,
        by: &Editor,
        after: &Project,
        revision: i64,
        planned: Planned,
    ) -> Edited {
        let note = note_since(session, self.base_revision, &by.reader);
        let mut answer = json!({ "ok": true, "revision": revision });
        planned.add_notes(&mut answer);
        add_length(&mut answer, after);
        let is_all_known = note.text.is_empty() || note.shows_all;
        if !note.text.is_empty() {
            answer["userChanges"] = note.text.into();
            answer["note"] = CHANGED.into();
        }
        let mut lines: Vec<_> = planned.ops.iter().map(|op| in_words(op, after)).collect();
        lines.extend(planned.followed);
        let added = planned.ops.iter().filter(|op| op["op"] == "add_track");
        let added = added
            .filter_map(|op| op["track"]["id"].as_str())
            .map(str::to_string);
        Edited {
            answer: ToolAnswer::value(&answer),
            given: is_all_known.then_some(revision),
            added_tracks: added.collect(),
            edit: Some(TurnEdit {
                revision,
                summary: self.summary.clone(),
                lines,
                at: None,
                media: None,
            }),
        }
    }
}

/// The agent's ops as plain ones, and what it has to be told about them.
#[derive(Debug, Default)]
struct Planned {
    ops: Vec<Value>,
    placed: Vec<Value>,
    retimed: Vec<String>,
    /// Lines about linked items that went along.
    followed: Vec<String>,
}

impl Planned {
    fn add_notes(&self, answer: &mut Value) {
        for (key, notes) in [
            ("placed", Value::from(self.placed.clone())),
            ("graphicsRetimed", self.retimed.clone().into()),
            ("linkedFollowed", self.followed.clone().into()),
        ] {
            if notes.as_array().is_some_and(|notes| !notes.is_empty()) {
                answer[key] = notes;
            }
        }
    }
}

fn plan(project: &Arc<Project>, ops: &[Value]) -> Result<Planned, String> {
    if let Some(problem) = unknown_op(ops) {
        return Err(problem);
    }
    let placed = expand_ops(project, ops, &PluginLooks::new())?;
    let notes = placed.notes.iter().map(|note| note.to_value()).collect();
    let read = placed.ops.iter().map(|op| Op::from_value(op.clone()));
    // Ops of a wrong shape go on as they are: the edit is refused with what is wrong.
    let Ok(read) = read.collect::<Result<Vec<_>, _>>() else {
        return Ok(Planned {
            ops: placed.ops,
            placed: notes,
            ..Planned::default()
        });
    };
    let retimed = with_graphic_retime(project, read);
    let followed = with_links(project, &retimed.ops)
        .map(|synced| link_lines(project, &retimed.ops, &synced))
        .unwrap_or_default();
    let mut all = placed.ops;
    let extra = retimed.ops.iter().skip(all.len()).map(JsonField::to_value);
    all.extend(extra.collect::<Vec<_>>());
    Ok(Planned {
        ops: all,
        placed: notes,
        retimed: retime_notes(&retimed.graphics, project.canvas.fps),
        followed,
    })
}

fn refused_early(problem: &str, revision: i64) -> Edited {
    let mut answer = json!({ "refused": problem });
    put(&mut answer, "shapes", shape_hint([problem]).into());
    answer["revision"] = revision.into();
    Edited {
        answer: ToolAnswer::refused_with(&answer),
        ..Edited::default()
    }
}

fn unknown_base(base: i64, revision: i64) -> Edited {
    let refused = format!(
        "baseRevision {base} isn't a revision you were given in this session (by project_read, an edit's result, the turn's note or a refusal). Call project_read and edit from what it returns."
    );
    Edited {
        answer: ToolAnswer::refused_with(&json!({ "refused": refused, "revision": revision })),
        ..Edited::default()
    }
}

fn add_length(answer: &mut Value, project: &Project) {
    let end = end_of(project);
    answer["duration"] = number(end);
    answer["seconds"] = seconds(end, project.canvas.fps);
}

fn put(answer: &mut Value, key: &str, value: Value) {
    if is_truthy(&value) {
        answer[key] = value;
    }
}
