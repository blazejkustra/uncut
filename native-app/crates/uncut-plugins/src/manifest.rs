//! What a plugin says about itself in its `uncut.module.json`.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use uncut_compat::json::Object;
use uncut_model::schema::Schema;
use uncut_model::validate_module;
use uncut_protocol::PluginSource;

pub const MANIFEST_FILE: &str = "uncut.module.json";
pub const FORMAT: &str = "uncut.module/1";
/// Nobody else may have the id of Uncut's own skills.
pub const SKILLS_PLUGIN: &str = "uncut.skills";

const PROBLEMS_SHOWN: usize = 3;
const DEFAULT_TIMEOUT: f64 = 120.0;

static FORMAT_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^uncut\\.module/[0-9]+$").expect("the pattern is a constant"));

/// A manifest that passed the checks.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub capabilities: Vec<String>,
    /// None for a plugin that only adds data.
    pub program: Option<Program>,
    pub all: Object,
}

/// How a plugin's program is started.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub command: String,
    pub arguments: Vec<String>,
    /// For one call, in seconds.
    pub timeout: f64,
}

/// Why a manifest is refused, in one sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestProblem {
    pub problem: String,
    pub id: Option<String>,
    pub name: Option<String>,
}

/// Checks a manifest that came from `uncut_compat::json::parse`.
pub fn check_manifest(
    raw: &Value,
    built_in: &HashSet<String>,
    source: PluginSource,
) -> Result<Manifest, ManifestProblem> {
    let problem = |problem: String| ManifestProblem {
        problem,
        id: text(raw, "id"),
        name: text(raw, "name"),
    };
    if let Some(format) = newer_format(raw) {
        return Err(problem(format!(
            "It's written for the plugin format {format}, which is newer than this Uncut \
             understands ({FORMAT}). Update Uncut to use it."
        )));
    }
    if let Some(reason) = format_problem(raw) {
        return Err(problem(reason));
    }
    let manifest = read(raw).ok_or_else(|| problem("Its manifest can't be read.".to_string()))?;
    match runtime_problem(raw).or_else(|| id_problem(&manifest.id, built_in, source)) {
        Some(reason) => Err(problem(reason)),
        None => Ok(manifest),
    }
}

fn newer_format(raw: &Value) -> Option<String> {
    let format = text(raw, "apiVersion")?;
    (FORMAT_SHAPE.is_match(&format) && format != FORMAT).then_some(format)
}

fn format_problem(raw: &Value) -> Option<String> {
    let problems = validate_module(raw);
    if !problems.is_empty() {
        let shown = problems.iter().take(PROBLEMS_SHOWN);
        let shown: Vec<_> = shown
            .map(|problem| format!("{} {}", problem.path, problem.message))
            .collect();
        let more = match problems.len().saturating_sub(PROBLEMS_SHOWN) {
            0 => String::new(),
            more => format!(", and {more} more"),
        };
        return Some(format!(
            "Its {MANIFEST_FILE} doesn't match the module format: {}{more}.",
            shown.join("; ")
        ));
    }
    let params = Schema::compile(raw.get("params")?);
    let reason = params.err().map(|error| describe(&error))?;
    Some(format!(
        "Its params use a schema that Uncut can't check: {reason}."
    ))
}

/// An error with what caused it.
pub(crate) fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}

fn runtime_problem(raw: &Value) -> Option<String> {
    let runtime = raw.get("runtime")?;
    let kind = text(runtime, "type").unwrap_or_default();
    match kind.as_str() {
        "data" if has_entries(raw.get("agentTools")) => Some(
            "It's a \"data\" plugin with agent tools; tools need a \"process\" plugin that runs a \
             program."
                .to_string(),
        ),
        "data" if !contributes_something(raw) => Some(
            "It's a \"data\" plugin that contributes nothing (no looks, components, rules, \
             filters, shader effects or skills)."
                .to_string(),
        ),
        "data" => None,
        "process" if text(runtime, "command").is_none_or(|command| command.is_empty()) => {
            Some("Its runtime has no command, so Uncut can't start it.".to_string())
        }
        "process" => None,
        other => Some(format!(
            "It's a \"{other}\" module; only \"process\" and \"data\" plugins load from a plugin \
             folder."
        )),
    }
}

fn contributes_something(raw: &Value) -> bool {
    let kinds = raw.get("contributes").and_then(Value::as_object);
    kinds.is_some_and(|kinds| kinds.values().any(|entries| has_entries(Some(entries))))
}

fn has_entries(list: Option<&Value>) -> bool {
    list.and_then(Value::as_array)
        .is_some_and(|list| !list.is_empty())
}

fn id_problem(id: &str, built_in: &HashSet<String>, source: PluginSource) -> Option<String> {
    if built_in.contains(id) {
        return Some(format!("Its id {id} belongs to a built-in module."));
    }
    let is_taken = source != PluginSource::Bundled && id == SKILLS_PLUGIN;
    is_taken.then(|| format!("Its id {id} belongs to Uncut's own skills, which can't be replaced."))
}

fn read(raw: &Value) -> Option<Manifest> {
    let runtime = raw.get("runtime")?;
    Some(Manifest {
        id: text(raw, "id")?,
        name: text(raw, "name")?,
        version: text(raw, "version")?,
        kind: text(raw, "kind")?,
        description: text(raw, "description").filter(|text| !text.is_empty()),
        author: text(raw, "author").filter(|text| !text.is_empty()),
        capabilities: texts(raw.get("capabilities")),
        program: text(runtime, "command")
            .filter(|_| text(runtime, "type").as_deref() == Some("process"))
            .map(|command| Program {
                command,
                arguments: texts(runtime.get("args")),
                timeout: runtime
                    .get("timeoutSeconds")
                    .and_then(Value::as_f64)
                    .unwrap_or(DEFAULT_TIMEOUT),
            }),
        all: raw.as_object()?.clone(),
    })
}

pub(crate) fn text(value: &Value, key: &str) -> Option<String> {
    Some(value.get(key)?.as_str()?.to_string())
}

pub(crate) fn texts(list: Option<&Value>) -> Vec<String> {
    let list = list.and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|text| Some(text.as_str()?.to_string()))
        .collect()
}
