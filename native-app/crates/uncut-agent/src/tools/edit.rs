//! `timeline_edit`: ops of the agent, planned and made as one edit of its turn.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json::{is_truthy, number};
use uncut_compat::text::{trim, utf16_len};
use uncut_core::arrange::{link_lines, with_links};
use uncut_core::edit::ignored_places;
use uncut_core::plan::agent::{
    expand_ops, expand_shaders, expand_subjects, project_diff, refusal_fixes, shape_hint,
    unknown_op,
};
use uncut_core::plan::{Desk, Look, retime_notes, with_graphic_retime};
use uncut_core::text::{has_another_look, name_font_of_look, name_shipped_font_in};
use uncut_model::{JsonField, Op, Project};
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;
use uncut_store::session::{AgentEdit, Edit, SessionError};

use super::gate::in_words;
use super::made::{Edited, Editor};
use super::outline::{end_of, seconds};
use super::scaled::scale_with_boxes;
use super::sights::Sights;
use super::{Arguments, Call, ToolAnswer, ToolPart};
use crate::hosts::Kit;
use crate::js::head;
use crate::notes::note_since;

/// The words of an op in a dry run.
const LONGEST_LINE: usize = 200;
const MOST_FIXES: usize = 6;
const CHANGED: &str = "The user or another agent changed the project since your read: userChanges shows what. Keep their changes.";

#[derive(Debug)]
struct EditAsked {
    ops: Vec<Value>,
    base_revision: i64,
    summary: String,
    is_dry_run: bool,
}

pub async fn edit(call: Call) -> ToolAnswer {
    let asked = match EditAsked::of(&call.arguments) {
        Ok(asked) => asked,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let kit = match &call.caller.hosts().workshop {
        Some(host) => host.kit(crate::hosts::Edit::of(&call.view)).await,
        None => Ok(Kit::default()),
    };
    let kit = match kit {
        Ok(kit) => kit,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    let sights = match Sights::gather(&call, &asked.ops, &kit).await {
        Ok(sights) => sights,
        Err(problem) => return refused_early(&problem, call.view.revision).answer,
    };
    let ducks = !asked.is_dry_run && asked.ops.iter().any(changes_mixer);
    let make =
        move |session: &mut EditingSession, by: &Editor| asked.make(session, by, &kit, &sights);
    let answer = call.caller.edit(Box::new(make)).await;
    if ducks && !answer.is_error {
        return with_ducking(&call, answer).await;
    }
    answer
}

fn changes_mixer(op: &Value) -> bool {
    op["op"] == "update_track" && op["set"].get("mixer").is_some()
}

/// Ducking needs to know how loud the sounds are that it follows.
async fn with_ducking(call: &Call, answer: ToolAnswer) -> ToolAnswer {
    let hosts = call.caller.hosts();
    let (Some(host), Some(view)) = (&hosts.analyzer, call.caller.view().await) else {
        return answer;
    };
    let measured = host.measure_ducking(crate::hosts::Edit::of(&view)).await;
    let Ok(Some(told)) = measured else {
        return answer;
    };
    let [ToolPart::Text(text), ..] = answer.parts.as_slice() else {
        return answer;
    };
    let Ok(Value::Object(mut fields)) = serde_json::from_str(text) else {
        return answer;
    };
    let place = fields.keys().position(|key| key == "userChanges");
    let place = place.unwrap_or(fields.len());
    fields.shift_insert(place, "ducking".to_owned(), told.into());
    ToolAnswer::value(&Value::Object(fields))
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

    /// Runs where the project is edited, so it is planned on the project it changes.
    fn make(
        &self,
        session: &mut EditingSession,
        by: &Editor,
        kit: &Kit,
        sights: &Sights,
    ) -> Edited {
        let before = Arc::clone(session.project());
        let planned = match plan(&before, &self.ops, kit, sights) {
            Ok(planned) => planned,
            Err(problem) => return refused_early(&problem, session.revision()),
        };
        if !by.given.contains(&self.base_revision) {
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
    /// Lines about objects that were lost on the way.
    tracked: Vec<String>,
    /// Lines about fields that change nothing.
    ignored: Vec<String>,
}

impl Planned {
    fn add_notes(&self, answer: &mut Value) {
        for (key, notes) in [
            ("placed", Value::from(self.placed.clone())),
            ("graphicsRetimed", self.retimed.clone().into()),
            ("linkedFollowed", self.followed.clone().into()),
            ("tracked", self.tracked.clone().into()),
            ("ignored", self.ignored.clone().into()),
        ] {
            if notes.as_array().is_some_and(|notes| !notes.is_empty()) {
                answer[key] = notes;
            }
        }
    }
}

fn plan(
    project: &Arc<Project>,
    ops: &[Value],
    kit: &Kit,
    sights: &Sights,
) -> Result<Planned, String> {
    if let Some(problem) = unknown_op(ops) {
        return Err(problem);
    }
    let expand = |ops: &[Value]| expand_ops(project, ops, &kit.looks);
    let mut tracked = Vec::new();
    let mut look = |desk: &Desk, look: &Look| sights.plan(desk, look, &mut tracked);
    let ops = expand_subjects(project, ops, |ops| Ok(expand(ops)?.ops), &mut look)?;
    let mut placed = expand(&ops)?;
    placed.ops = expand_shaders(placed.ops, &kit.shaders)?;
    scale_with_boxes(project, &mut placed.ops);
    name_fonts(project, &mut placed.ops);
    let notes = placed.notes.iter().map(|note| note.to_value()).collect();
    let read = placed.ops.iter().map(|op| Op::from_value(op.clone()));
    // Ops of a wrong shape go on as they are: the edit is refused with what is wrong.
    let Ok(read) = read.collect::<Result<Vec<_>, _>>() else {
        return Ok(Planned {
            ops: placed.ops,
            placed: notes,
            tracked,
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
        tracked,
        ignored: ignored_places(project, &retimed.ops),
    })
}

/// New texts and captions, and those with another look, look the same on every machine.
fn name_fonts(project: &Project, ops: &mut [Value]) {
    for op in ops {
        if op["op"] == "insert_item" {
            if let Some(item) = op.get_mut("item").and_then(Value::as_object_mut) {
                name_shipped_font_in(project, item);
            }
        } else if op["op"] == "update_item" {
            name_font_of_new_look(project, op);
        }
    }
}

fn name_font_of_new_look(project: &Project, op: &mut Value) {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    let item = items.find(|item| op["item"] == *item.id);
    let set = op.get_mut("set").and_then(Value::as_object_mut);
    if let (Some(item), Some(set)) = (item, set)
        && has_another_look(item, set)
    {
        name_font_of_look(project, item, set);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_says_which_fields_a_graphic_ignores() {
        let project = json!({
            "format": "uncut/0",
            "name": "Ignored",
            "media": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": [{ "id": "over", "kind": "video", "name": "Over", "items": [{
                "id": "chart", "type": "graphic", "src": "graphics/chart.js", "start": 0,
                "duration": 60, "transform": { "x": 40 },
            }] }],
        });
        let project = Arc::new(Project::from_value(project).unwrap());
        let told = |transform: Value| {
            let set = json!({ "transform": transform });
            let op = json!({ "op": "update_item", "item": "chart", "set": set });
            let planned = plan(&project, &[op], &Kit::default(), &Sights::default()).unwrap();
            let mut answer = json!({});
            planned.add_notes(&mut answer);
            answer["ignored"][0].as_str().map(str::to_owned)
        };
        let line = told(json!({ "x": 40, "y": 200, "scale": 0.5, "opacity": 0.5 })).unwrap();
        assert!(line.contains("transform y, scale has no effect"), "{line}");
        assert!(line.contains("graphic_elements"), "{line}");
        assert_eq!(told(json!({ "x": 40, "opacity": 0.5 })), None);
    }
}
