//! The projects, ops and patches in the judge's cases, read into types and written back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uncut_compat::json;
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Modules, Op, Project, validate_ops, validate_project};

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

fn case_files(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in folder.read_dir().unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            case_files(&path, files);
        } else if path.extension().is_some_and(|kind| kind == "jsonl") {
            files.push(path);
        }
    }
}

fn for_each_line(mut check: impl FnMut(&str, &Value)) {
    let mut files = Vec::new();
    let folder = Path::new(REPOSITORY).join("native-app/judge/cases");
    case_files(&folder, &mut files);
    for file in files {
        for line in std::fs::read_to_string(file).unwrap().lines() {
            check(line, &json::parse(line).unwrap());
        }
    }
}

/// The project of every case that has one. Definitions come before the cases that use them.
fn for_each_project(mut check: impl FnMut(&Value, &Value)) {
    let mut defined = HashMap::new();
    for_each_line(|_, line| {
        if let Some(name) = line.get("define") {
            defined.insert(name.as_str().unwrap().to_string(), line["project"].clone());
            check(line, &line["project"]);
        }
        let Some(project) = line.pointer("/input/project") else {
            return;
        };
        let project = match (project, project.get("base")) {
            (Value::String(name), _) => defined[name].clone(),
            (_, Some(Value::String(base))) => {
                let patch = Patch::from_value(&project["patch"]).unwrap();
                patch.apply(defined[base].clone()).unwrap()
            }
            _ => project.clone(),
        };
        check(line, &project);
    });
}

#[test]
fn every_line_is_written_as_node_wrote_it() {
    let mut lines = 0;
    for_each_line(|text, line| {
        assert_eq!(json::stringify(line), text);
        lines += 1;
    });
    assert!(lines > 1500, "only {lines} lines");
}

#[test]
fn projects_keep_every_byte() {
    let modules = Modules::load(&Path::new(REPOSITORY).join("spec/modules/builtin")).unwrap();
    let (mut kept, mut unreadable) = (0, 0);
    for_each_project(|line, value| match Project::from_value(value.clone()) {
        Ok(project) => {
            let written = json::stringify(&project.to_value());
            assert_eq!(written, json::stringify(value), "{}", line["id"]);
            kept += 1;
        }
        Err(error) => {
            let problems = validate_project(value, &modules);
            let is_refused = problems.iter().any(|problem| problem.code == "schema");
            assert!(is_refused, "{}: {error}", line["id"]);
            unreadable += 1;
        }
    });
    assert!(kept > 1000 && unreadable > 50, "{kept} and {unreadable}");
}

#[test]
fn ops_keep_every_field() {
    let mut names = std::collections::BTreeSet::new();
    let mut check = |ops: &Value| {
        if !validate_ops(ops).is_empty() {
            return;
        }
        for value in ops.as_array().unwrap() {
            let op = Op::from_value(value.clone()).unwrap();
            assert!(json::equal(&op.to_value(), value), "{value}");
            names.insert(op.name());
        }
    };
    for_each_line(|_, line| {
        if let Some(ops) = line.pointer("/input/ops") {
            check(ops);
        }
        let steps = line.pointer("/input/steps").and_then(Value::as_array);
        for step in steps.into_iter().flatten() {
            check(step.get("ops").unwrap_or(&Value::Null));
        }
    });
    let mut known = Op::NAMES.to_vec();
    known.sort_unstable();
    assert_eq!(names.into_iter().collect::<Vec<_>>(), known);
}

fn sorted_changes(patch: &Value) -> Vec<String> {
    let mut changes: Vec<_> = patch
        .as_array()
        .unwrap()
        .iter()
        .map(json::stringify)
        .collect();
    changes.sort();
    changes
}

/// Each edit in the cases holds the patch the TypeScript server made for it. A patch doesn't carry
/// the order of keys, which gives the changes their order.
#[test]
fn patches_are_the_ones_the_server_makes() {
    let mut compared = 0;
    for_each_project(|line, project| {
        let steps = line.pointer("/expect/ok/steps").and_then(Value::as_array);
        let mut project = project.clone();
        for (index, step) in steps.into_iter().flatten().enumerate() {
            let Some(expected) = step.pointer("/ok/patch") else {
                continue;
            };
            let patch = Patch::from_value(expected).unwrap();
            assert_eq!(
                json::stringify(&patch.to_value()),
                json::stringify(expected)
            );
            let next = patch.apply(project.clone()).unwrap();
            let made = Patch::between(&project, &next).to_value();
            assert_eq!(
                sorted_changes(&made),
                sorted_changes(expected),
                "{}",
                line["id"]
            );
            compared += 1;
            if line["input"]["steps"][index].get("dryRun") != Some(&Value::Bool(true)) {
                project = next;
            }
        }
    });
    assert!(compared > 500, "only {compared} patches");
}
