//! Edits that only apply their ops: no links that follow, no newer edits, no undo.

use std::sync::Arc;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use uncut_core::edit::{inert_field_problem, name_problem};
use uncut_core::{Actor, Base, apply_edit};
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Modules, Op, Problem, Project, validate_ops};
use uncut_store::session::{EditRefusal, RefusalKind};

use super::{look, refused, valid_project};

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

pub struct Session<'a> {
    modules: &'a Modules,
    project: Open,
    revision: i64,
}

impl<'a> Session<'a> {
    pub fn new(modules: &'a Modules, project: &Value) -> Self {
        Self {
            modules,
            project: match valid_project(modules, project) {
                Some(project) => Open::Valid(project),
                None => Open::Given(project.clone()),
            },
            revision: 0,
        }
    }

    pub fn answer(&mut self, step: &Value) -> Result<Value> {
        match step["do"].as_str() {
            Some("edit") => Ok(self.edit(step).unwrap_or_else(|refusal| refused(&refusal))),
            Some("look") => look(&self.project.to_value(), &step["frames"]),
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

    fn edit(&mut self, step: &Value) -> Result<Value, EditRefusal> {
        let ops = &step["ops"];
        let problems = validate_ops(ops);
        let malformed = |problems| EditRefusal {
            kind: RefusalKind::Malformed,
            message: "The edit is malformed".to_owned(),
            problems,
        };
        if !problems.is_empty() {
            return Err(malformed(problems));
        }
        let ops = Vec::<Op>::from_value(ops.clone());
        let ops =
            ops.map_err(|error| malformed(vec![Problem::new("op", "/", error.to_string())]))?;
        let base = step.get("baseRevision").and_then(Value::as_i64);
        if let Some(base) = base.filter(|base| *base > self.revision) {
            return Err(EditRefusal::of_future_base(base, self.revision));
        }
        let is_agents = step.get("agent").is_some();
        if is_agents {
            self.refuse_inert(&ops)?;
        }
        let actor = if is_agents { Actor::Agent } else { Actor::User };
        let edited = apply_edit(self.project.base(), &ops, actor, self.modules);
        let edited = edited.map_err(|error| EditRefusal {
            kind: RefusalKind::Edit,
            message: error.message,
            problems: error.problems,
        })?;
        if let Some(problem) = name_problem(&edited.name) {
            return Err(refusal_of(RefusalKind::Name, problem));
        }
        let before = self.project.to_value();
        let patch = Patch::between(&before, &edited.to_value()).to_value();
        if !(is_agents && step["dryRun"] == true) {
            self.project = Open::Valid(edited);
            self.revision += 1;
        }
        Ok(self.state(patch))
    }

    fn refuse_inert(&self, ops: &[Op]) -> Result<(), EditRefusal> {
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
            Some(problem) => Err(refusal_of(RefusalKind::Inert, problem)),
            None => Ok(()),
        }
    }
}

fn refusal_of(kind: RefusalKind, problem: Problem) -> EditRefusal {
    EditRefusal {
        kind,
        message: problem.message.clone(),
        problems: vec![problem],
    }
}
