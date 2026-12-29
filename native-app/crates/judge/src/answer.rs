use std::io::{Write, stdout};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use uncut_compat::json;
use uncut_model::{Module, Modules, Problem, validate_module, validate_ops, validate_project};

use crate::cases::{self, Case, Line, Projects};
use crate::checks;
use crate::edits;
use crate::effects;
use crate::files::Input;
use crate::frames;
use crate::interchange;
use crate::keymap;
use crate::library;
use crate::plans;
use crate::sounds;
use crate::spoken;
use crate::worker::Worker;

/// Answers a function from its input and the project the input names.
type Function = fn(&Arc<Modules>, &Value, &Value) -> Result<Value>;

const FUNCTIONS: [(&str, Function); 32] = [
    ("validate.project", |modules, input, project| {
        let modules = modules_for(modules, input)?;
        Ok(problems(validate_project(project, &modules)))
    }),
    ("validate.ops", |_, input, _| {
        Ok(problems(validate_ops(&input["ops"])))
    }),
    ("validate.module", |_, input, _| {
        Ok(problems(validate_module(&input["manifest"])))
    }),
    ("timeline.layout", |_, _, project| frames::layout(project)),
    ("timeline.flatten", |_, _, project| frames::flatten(project)),
    ("timeline.visualsAt", |_, input, project| {
        frames::visuals_at(project, &input["frames"])
    }),
    ("audio.audibleAt", |_, input, project| {
        sounds::audible_at(project, &input["frames"], input.get("envelopes"))
    }),
    ("audio.outputGains", |_, input, project| {
        sounds::output_gains(project, &input["at"])
    }),
    ("audio.duckCurves", |_, input, project| {
        sounds::duck_curves(project, &input["envelopes"], &input["frames"])
    }),
    ("audio.stages", |_, input, project| {
        effects::stages(project, input.get("envelopes"))
    }),
    ("audio.responseDb", |_, input, project| {
        effects::responses(project, &input["hz"], &input["levels"])
    }),
    ("audio.mixNote", |_, _, project| sounds::mix_note(project)),
    ("checks.run", |_, input, project| {
        checks::run(input, project)
    }),
    ("checks.soundSheet", |_, input, project| {
        checks::sound_sheet(input, project)
    }),
    ("checks.soundRoles", |_, input, project| {
        checks::sound_roles(input, project)
    }),
    ("checks.rules", |_, input, _| checks::rules(input)),
    ("checks.switch", |_, input, project| {
        checks::switch(input, project)
    }),
    ("checks.pluginFindings", |_, input, _| {
        checks::plugin_findings(input)
    }),
    ("edit.session", edits::session),
    ("apply.session", edits::plain_session),
    ("library.search", |_, input, _| library::search(input)),
    ("library.bundled", |_, input, _| library::bundled(input)),
    ("library.files", |_, input, _| library::files(input)),
    ("library.credits", |_, _, project| library::credits(project)),
    ("library.words", |_, input, _| library::words(input)),
    ("keymap.changes", |_, input, _| keymap::changes(input)),
    ("keymap.stored", |_, input, _| keymap::stored(input)),
    ("keymap.reserved", |_, input, _| keymap::is_reserved(input)),
    ("keymap.written", |_, input, _| keymap::written(input)),
    ("interchange.write", |_, input, project| {
        interchange::write(input, project)
    }),
    ("interchange.read", |_, input, _| interchange::read(input)),
    ("interchange.plan", |_, input, project| {
        interchange::plan(input, project)
    }),
];

fn problems(problems: Vec<Problem>) -> Value {
    problems.iter().map(Problem::to_value).collect()
}

fn modules_for(installed: &Modules, input: &Value) -> Result<Modules> {
    let list = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    let mut modules = installed.clone();
    for id in list("withoutModules") {
        modules.remove(id.as_str().context("a module id is a text")?);
    }
    for manifest in list("extraModules") {
        let manifest = manifest.as_object().context("a manifest is an object")?;
        modules.insert(Module::from_manifest(manifest.clone())?);
    }
    Ok(modules)
}

fn planner(function: &str) -> Option<plans::Planner> {
    plans::planner(function).or_else(|| spoken::planner(function))
}

/// The answer of the Rust crates to a case: `{"ok"}`, `{"refused"}` or `{"crash"}`.
pub struct Answerer {
    modules: Arc<Modules>,
    worker: Worker,
}

impl Answerer {
    pub fn new(modules: &Path) -> Result<Self> {
        let modules = Modules::load(modules).context("reading the built-in modules")?;
        Ok(Self {
            modules: Arc::new(modules),
            worker: Worker::default(),
        })
    }

    pub fn knows(&self, function: &str) -> bool {
        FUNCTIONS.iter().any(|(known, _)| *known == function) || planner(function).is_some()
    }

    pub fn answer(&self, projects: &Projects, case: &Case) -> Value {
        let answer = match planner(&case.function) {
            Some(planner) => self.call(
                move |modules, input, project| plans::answer(planner, modules, input, project),
                projects,
                case,
            ),
            None => self
                .function(&case.function)
                .and_then(|function| self.call(function, projects, case)),
        };
        match answer {
            Ok(answer) => json!({ "ok": answer }),
            Err(error) => json!({ "crash": format!("{error:#}") }),
        }
    }

    fn function(&self, name: &str) -> Result<Function> {
        match FUNCTIONS.iter().find(|(known, _)| *known == name) {
            Some((_, function)) => Ok(*function),
            None => bail!("no such function: {name}"),
        }
    }

    fn call(
        &self,
        function: impl FnOnce(&Arc<Modules>, &Value, &Value) -> Result<Value> + Send + 'static,
        projects: &Projects,
        case: &Case,
    ) -> Result<Value> {
        let project = match case.input.get("project") {
            Some(reference) => projects.resolve(reference)?,
            None => Value::Null,
        };
        let modules = Arc::clone(&self.modules);
        let input = case.input.clone();
        self.worker
            .run(move || function(&modules, &input, &project))?
    }
}

pub fn print_answers(answerer: &Answerer, inputs: Vec<Input>, only: Option<&str>) -> Result<()> {
    let mut output = stdout().lock();
    let mut projects = Projects::default();
    for line in inputs.into_iter().flat_map(cases::read) {
        match line? {
            Line::Definition { name, project } => projects.define(name, project),
            Line::Case(case) if only.is_none_or(|only| only == case.id) => {
                let mut line = json!({ "id": case.id });
                let Value::Object(answer) = answerer.answer(&projects, &case) else {
                    bail!("an answer is an object");
                };
                line.as_object_mut()
                    .context("a line is an object")?
                    .extend(answer);
                writeln!(output, "{}", json::stringify(&line))?;
            }
            Line::Case(_) => {}
        }
    }
    Ok(())
}
