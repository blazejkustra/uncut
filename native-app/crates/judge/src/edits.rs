//! The answers to editing sessions, as far as they only apply ops: no links that follow, no newer
//! edits, no undo.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use uncut_core::edit::{inert_field_problem, name_problem};
use uncut_core::{Actor, Base, apply_edit};
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Modules, Op, Problem, Project, validate_ops, validate_project};

use crate::{frames, sounds};

/// Item fields that make other items follow an edit.
const LINKS: [&str; 2] = ["link", "linkedTo"];

pub fn session(modules: &Modules, input: &Value, project: &Value) -> Result<Value> {
    let steps = input["steps"].as_array().context("steps is a list")?;
    let mut session = Session::new(modules, project);
    let answers = steps.iter().map(|step| session.answer(step));
    let answers: Value = answers.collect::<Result<_>>()?;
    Ok(json!({ "steps": answers }))
}

/// Whether a session asks for nothing but applied ops: only edits and looks, no links, and every
/// edit sent by someone who saw the newest project. `expected` tells the revisions.
pub fn only_applies(input: &Value, project: &Value, expected: &Value) -> bool {
    let steps = input["steps"].as_array().into_iter().flatten();
    let answers = expected["ok"]["steps"].as_array().into_iter().flatten();
    let mut revision = Value::from(0);
    for (step, answer) in steps.zip(answers) {
        let is_known = matches!(step["do"].as_str(), Some("edit" | "look" | "convertLinks"));
        let base = step.get("baseRevision").unwrap_or(&revision);
        if !is_known || *base != revision {
            return false;
        }
        if let Some(next) = answer.pointer("/ok/revision") {
            revision = next.clone();
        }
    }
    !has_links(project) && !has_links(&input["steps"])
}

fn has_links(value: &Value) -> bool {
    match value {
        Value::Array(list) => list.iter().any(has_links),
        Value::Object(object) => {
            let is_linked = |key: &&str| object.get(*key).is_some_and(|link| !link.is_null());
            LINKS.iter().any(is_linked) || object.values().any(has_links)
        }
        _ => false,
    }
}

struct Refusal {
    kind: &'static str,
    message: String,
    problems: Vec<Problem>,
}

/// The open project. One that isn't valid stays as it was given until an edit puts it right.
enum Open {
    Valid(Arc<Project>),
    Given(Value),
}

impl Open {
    fn to_value(&self) -> Value {
        match self {
            Self::Valid(project) => project.to_value(),
            Self::Given(value) => value.clone(),
        }
    }

    fn base(&self) -> Base<'_> {
        match self {
            Self::Valid(project) => Base::Project(project),
            Self::Given(value) => Base::Unchecked(value),
        }
    }
}

struct Session<'a> {
    modules: &'a Modules,
    project: Open,
    revision: u64,
}

impl<'a> Session<'a> {
    fn new(modules: &'a Modules, project: &Value) -> Self {
        let read = Project::from_value(project.clone()).ok();
        let valid = read.filter(|_| validate_project(project, modules).is_empty());
        Self {
            modules,
            project: match valid {
                Some(project) => Open::Valid(Arc::new(project)),
                None => Open::Given(project.clone()),
            },
            revision: 0,
        }
    }

    fn answer(&mut self, step: &Value) -> Result<Value> {
        match step["do"].as_str() {
            Some("edit") => Ok(self.edit(step).unwrap_or_else(refused)),
            Some("look") => self.look(&step["frames"]),
            Some("convertLinks") if !has_links(&self.project.to_value()) => {
                Ok(self.state(Value::Array(Vec::new())))
            }
            _ => bail!("a step this can't take yet: {}", step["do"]),
        }
    }

    fn state(&self, patch: Value) -> Value {
        json!({ "ok": {
            "revision": self.revision,
            "canUndo": self.revision > 0,
            "canRedo": false,
            "patch": patch,
        } })
    }

    fn edit(&mut self, step: &Value) -> Result<Value, Refusal> {
        let ops = &step["ops"];
        let problems = validate_ops(ops);
        let malformed = |problems| Refusal {
            kind: "malformed",
            message: "The edit is malformed".to_owned(),
            problems,
        };
        if !problems.is_empty() {
            return Err(malformed(problems));
        }
        let ops = Vec::<Op>::from_value(ops.clone());
        let ops =
            ops.map_err(|error| malformed(vec![Problem::new("op", "/", error.to_string())]))?;
        let is_agents = step.get("agent").is_some();
        if is_agents {
            self.refuse_inert(&ops)?;
        }
        let actor = if is_agents { Actor::Agent } else { Actor::User };
        let edited = apply_edit(self.project.base(), &ops, actor, self.modules);
        let edited = edited.map_err(|error| Refusal {
            kind: "edit",
            message: error.message,
            problems: error.problems,
        })?;
        if let Some(problem) = name_problem(&edited.name) {
            return Err(Refusal::of("name", problem));
        }
        let before = self.project.to_value();
        let patch = Patch::between(&before, &edited.to_value()).to_value();
        if !(is_agents && step["dryRun"] == true) {
            self.project = Open::Valid(edited);
            self.revision += 1;
        }
        Ok(self.state(patch))
    }

    fn refuse_inert(&self, ops: &[Op]) -> Result<(), Refusal> {
        let given;
        let project = match &self.project {
            Open::Valid(project) => project,
            Open::Given(value) => match Project::from_value(value.clone()) {
                Ok(project) => {
                    given = Arc::new(project);
                    &given
                }
                Err(_) => return Ok(()),
            },
        };
        match inert_field_problem(project, ops) {
            Some(problem) => Err(Refusal::of("inert", problem)),
            None => Ok(()),
        }
    }

    fn look(&self, at: &Value) -> Result<Value> {
        let project = self.project.to_value();
        let mut looks = Map::new();
        looks.insert("layout".to_owned(), frames::layout(&project)?);
        looks.insert("visualsAt".to_owned(), frames::visuals_at(&project, at)?);
        looks.insert(
            "audibleAt".to_owned(),
            sounds::audible_at(&project, at, None)?,
        );
        Ok(Value::Object(looks))
    }
}

impl Refusal {
    fn of(kind: &'static str, problem: Problem) -> Self {
        Self {
            kind,
            message: problem.message.clone(),
            problems: vec![problem],
        }
    }
}

fn refused(refusal: Refusal) -> Value {
    let details: Value = refusal.problems.iter().map(Problem::to_value).collect();
    json!({ "refused": {
        "kind": refusal.kind,
        "message": refusal.message,
        "details": details,
    } })
}
