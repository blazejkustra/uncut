use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::json;

use super::{detail_text, parse_embedded};
use crate::problem::Problem;
use crate::schema::{IssueDetail, Schema};

const UNSAFE_KEYS: [&str; 3] = ["__proto__", "constructor", "prototype"];
const OP_KINDS: &str = "/$defs/op/oneOf";

/// One schema per kind of op, so that a bad op gets the messages of its kind only.
static OP_SCHEMAS: LazyLock<HashMap<String, Schema>> = LazyLock::new(|| {
    let document = parse_embedded(include_str!(
        "../../../../../spec/schema/edit-ops.schema.json"
    ));
    let kinds = document
        .pointer(OP_KINDS)
        .and_then(Value::as_array)
        .expect("edit-ops.schema.json lists the kinds of op");
    kinds
        .iter()
        .enumerate()
        .map(|(index, kind)| {
            let name = kind
                .pointer("/properties/op/const")
                .and_then(Value::as_str)
                .expect("every kind of op has a name");
            let schema = Schema::compile_part(&document, &format!("{OP_KINDS}/{index}"))
                .expect("the evaluator covers edit-ops.schema.json");
            (name.to_string(), schema)
        })
        .collect()
});

/// What is wrong with the ops of an edit, before they meet a project. Any JSON is fine as input, if
/// it comes from `uncut_compat::json::parse`.
pub fn validate_ops(ops: &Value) -> Vec<Problem> {
    let ops = match ops.as_array() {
        Some(ops) if !ops.is_empty() => ops,
        _ => return vec![Problem::new("ops", "/", "an edit needs at least one op")],
    };
    let mut problems = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        check_op(op, &format!("/{index}"), &mut problems);
    }
    problems
}

fn check_op(op: &Value, path: &str, problems: &mut Vec<Problem>) {
    find_unsafe_keys(op, path, problems);
    let name = op.get("op");
    let known = name
        .and_then(Value::as_str)
        .and_then(|name| Some((name, OP_SCHEMAS.get(name)?)));
    let Some((name, schema)) = known else {
        let shown = name.map_or("undefined".to_string(), json::stringify);
        let message = format!("unknown op {shown}");
        problems.push(Problem::new("unknown-op", format!("{path}/op"), message));
        return;
    };
    for issue in schema.issues(op) {
        let detail = match &issue.detail {
            IssueDetail::UnevaluatedProperty(_) => String::new(),
            detail => detail_text(detail),
        };
        let message = format!("{name}: {}{detail}", issue.message);
        problems.push(Problem::new(
            "schema",
            format!("{path}{}", issue.path),
            message,
        ));
    }
    let renames = op
        .get("set")
        .and_then(Value::as_object)
        .is_some_and(|set| set.contains_key("id"));
    if name == "update_item" && renames {
        problems.push(Problem::new(
            "rename",
            format!("{path}/set/id"),
            "an item's id can't be changed",
        ));
    }
}

fn find_unsafe_keys(value: &Value, path: &str, problems: &mut Vec<Problem>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                let path = format!("{path}/{key}");
                if UNSAFE_KEYS.contains(&key.as_str()) {
                    let message = format!("\"{key}\" is not allowed");
                    problems.push(Problem::new("unsafe-key", path, message));
                } else {
                    find_unsafe_keys(value, &path, problems);
                }
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                find_unsafe_keys(item, &format!("{path}/{index}"), problems);
            }
        }
        _ => {}
    }
}
