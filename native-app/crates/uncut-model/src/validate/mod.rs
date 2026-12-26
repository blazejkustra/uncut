//! The answers of the TypeScript core's `validate.ts`, text for text.

mod change;
mod looks;
mod ops;
mod project;

use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::json;

pub use change::validate_change;
pub use looks::look_problems;
pub use ops::validate_ops;
pub use project::{validate_project, validate_rules};

use crate::module::Module;
use crate::problem::Problem;
use crate::schema::{IssueDetail, Schema};

static PROJECT_SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    compile_embedded(include_str!(
        "../../../../../spec/schema/project.schema.json"
    ))
});
static MODULE_SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    compile_embedded(include_str!(
        "../../../../../spec/schema/module.schema.json"
    ))
});

fn parse_embedded(text: &str) -> Value {
    json::parse(text).expect("the schemas in spec/schema are JSON")
}

fn compile_embedded(text: &str) -> Schema {
    Schema::compile(&parse_embedded(text)).expect("the evaluator covers the schemas in spec/schema")
}

/// What is wrong with a module's manifest. The value must come from `uncut_compat::json::parse`.
pub fn validate_module(manifest: &Value) -> Vec<Problem> {
    MODULE_SCHEMA
        .issues(manifest)
        .into_iter()
        .map(|issue| {
            let message = match &issue.detail {
                IssueDetail::AdditionalProperty(_) => issue.message + &detail_text(&issue.detail),
                _ => issue.message,
            };
            Problem::new("schema", path_or_root(issue.path), message)
        })
        .collect()
}

fn path_or_root(path: String) -> String {
    if path.is_empty() {
        "/".to_string()
    } else {
        path
    }
}

/// What the TypeScript app adds to ajv's message. A property without a name adds nothing.
fn detail_text(detail: &IssueDetail) -> String {
    match detail {
        IssueDetail::None => String::new(),
        IssueDetail::AllowedValues(values) => format!(" ({values})"),
        IssueDetail::AdditionalProperty(key) | IssueDetail::UnevaluatedProperty(key) => {
            if key.is_empty() {
                String::new()
            } else {
                format!(": {key}")
            }
        }
    }
}

fn params_problems(module: &Module, params: &Value, path: &str) -> Vec<Problem> {
    let Some(schema) = &module.params else {
        return Vec::new();
    };
    schema
        .issues(params)
        .into_iter()
        .map(|issue| {
            let detail = match issue.detail {
                IssueDetail::UnevaluatedProperty(_) => String::new(),
                detail => detail_text(&detail),
            };
            let message = format!("{}: {}{detail}", module.id, issue.message);
            Problem::new("params", format!("{path}{}", issue.path), message)
        })
        .collect()
}
