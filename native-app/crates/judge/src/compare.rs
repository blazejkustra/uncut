use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use uncut_compat::json;

use crate::cases::{self, Case, Line, Projects};
use crate::files;
use crate::frames::with_resting_values;
use crate::session::session_difference;
use crate::tolerance::{Rule, Tolerances};

const SHOWN_LENGTH: usize = 200;

/// The first difference between what a case expects and an answer.
pub fn answer_difference(
    projects: &Projects,
    tolerances: &Tolerances,
    case: &Case,
    expected: &Value,
    actual: &Value,
) -> Result<Option<String>> {
    let Some(rule) = tolerances.rule(&case.tolerance) else {
        return Ok(Some(format!("no tolerance named {}", case.tolerance)));
    };
    if let Some(crash) = actual.get("crash") {
        return Ok(Some(format!("crash: {}", json::to_text(crash))));
    }
    if case.function.ends_with(".session")
        && let (Some(expected), Some(actual)) = (expected.get("ok"), actual.get("ok"))
    {
        return session_difference(projects, case, expected, actual, rule);
    }
    if case.function == "timeline.visualsAt" {
        let (expected, actual) = (with_resting_values(expected), with_resting_values(actual));
        return Ok(difference(&expected, &actual, rule, ""));
    }
    Ok(difference(expected, actual, rule, ""))
}

/// The first place where two values differ, and how.
pub fn difference(expected: &Value, actual: &Value, rule: Rule, path: &str) -> Option<String> {
    match (expected, actual) {
        (Value::Number(a), Value::Number(b)) => {
            let is_close = a
                .as_f64()
                .zip(b.as_f64())
                .is_some_and(|(a, b)| rule.accepts(a, b));
            (!is_close).then(|| differs(path, Some(expected), Some(actual)))
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!(
                    "{path}: expected {} entries, got {}: {} against {}",
                    a.len(),
                    b.len(),
                    show(Some(expected)),
                    show(Some(actual))
                ));
            }
            a.iter()
                .zip(b)
                .enumerate()
                .find_map(|(index, (a, b))| difference(a, b, rule, &format!("{path}/{index}")))
        }
        (Value::Object(a), Value::Object(b)) => {
            let only_actual = b.keys().filter(|key| !a.contains_key(*key));
            a.keys().chain(only_actual).find_map(|key| {
                let path = format!("{path}/{key}");
                match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => difference(a, b, rule, &path),
                    (a, b) => Some(differs(&path, a, b)),
                }
            })
        }
        _ => (expected != actual).then(|| differs(path, Some(expected), Some(actual))),
    }
}

fn differs(path: &str, expected: Option<&Value>, actual: Option<&Value>) -> String {
    let path = if path.is_empty() { "/" } else { path };
    format!("{path}: expected {}, got {}", show(expected), show(actual))
}

fn show(value: Option<&Value>) -> String {
    let text = value.map_or_else(|| "nothing".to_string(), json::stringify);
    text.chars().take(SHOWN_LENGTH).collect()
}

/// Compares two files of answers to the same cases. A missing answer is a difference.
pub fn diff_files(
    expected: &Path,
    actual: &Path,
    paths: &[PathBuf],
    tolerances: &Tolerances,
) -> Result<bool> {
    let (expected, actual) = (read_answers(expected)?, read_answers(actual)?);
    let mut projects = Projects::default();
    let mut agreed = 0;
    let mut total = 0;
    for line in files::open(paths)?.into_iter().flat_map(cases::read) {
        let case = match line? {
            Line::Definition { name, project } => {
                projects.define(name, project);
                continue;
            }
            Line::Case(case) => case,
        };
        total += 1;
        let found = match (expected.get(&case.id), actual.get(&case.id)) {
            (Some(expected), Some(actual)) => {
                answer_difference(&projects, tolerances, &case, expected, actual)?
            }
            (None, _) => Some("no expected answer".to_string()),
            (_, None) => Some("no answer".to_string()),
        };
        match found {
            Some(difference) => println!("DIFFERS {} {difference}", case.id),
            None => agreed += 1,
        }
    }
    println!("{agreed} of {total} cases agree");
    Ok(total > 0 && agreed == total)
}

fn read_answers(path: &Path) -> Result<HashMap<String, Value>> {
    let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let mut answers = HashMap::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let Value::Object(mut answer) = json::parse(line)? else {
            bail!("{}: an answer is an object", path.display());
        };
        let Some(Value::String(id)) = answer.shift_remove("id") else {
            bail!("{}: an answer needs an id", path.display());
        };
        answers.insert(id, Value::Object(answer));
    }
    Ok(answers)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn found(expected: Value, actual: Value) -> Option<String> {
        difference(&expected, &actual, Rule::default(), "")
    }

    #[test]
    fn the_order_of_keys_is_free_and_of_items_is_not() {
        assert_eq!(
            found(json!({"a": 1, "b": 2}), json!({"b": 2, "a": 1})),
            None
        );
        assert!(found(json!([1, 2]), json!([2, 1])).is_some());
    }

    #[test]
    fn absent_and_null_differ() {
        let difference = found(json!({"a": [{"b": null}]}), json!({"a": [{}]}));
        assert_eq!(difference.unwrap(), "/a/0/b: expected null, got nothing");
        assert!(found(json!({}), json!({"a": null})).is_some());
    }

    #[test]
    fn kinds_and_lengths_differ() {
        assert!(found(json!([]), json!({})).is_some());
        assert!(found(json!([1]), json!([1, 1])).is_some());
        assert!(found(json!("1"), json!(1)).is_some());
    }
}
