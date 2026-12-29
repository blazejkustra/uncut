//! Answers of the TypeScript core, made by judge/ts/model.ts.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use uncut_compat::json as js;
use uncut_model::shader::{shader_problems, shader_value_problems};
use uncut_model::{Module, Modules, Problem, Project, look_problems, validate_project};

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

fn answers(function: &str) -> impl Iterator<Item = (Value, Value)> {
    let file = std::env::var_os("UNCUT_NODE_ANSWERS").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/node.jsonl")),
        PathBuf::from,
    );
    let answers: Vec<_> = std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|line| js::parse(line).unwrap())
        .filter(|line| line["fn"] == *function)
        .map(|line| (line["input"].clone(), line["expect"].clone()))
        .collect();
    assert!(!answers.is_empty(), "no answers of {function}");
    answers.into_iter()
}

fn modules() -> Modules {
    Modules::load(&Path::new(REPOSITORY).join("spec/modules/builtin")).unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

#[test]
fn the_example_projects_are_valid_and_written_as_node_writes_them() {
    let modules = modules();
    for (path, expected) in answers("file") {
        let path = Path::new(REPOSITORY).join(path.as_str().unwrap());
        let text = std::fs::read_to_string(path).unwrap();
        let project = Project::from_file_text(&text).unwrap();
        assert_eq!(project.to_file_text(), expected.as_str().unwrap());
        assert_eq!(validate_project(&js::parse(&text).unwrap(), &modules), []);
    }
}

#[test]
fn looks() {
    let installed = modules();
    for (looks, expected) in answers("looks") {
        let mut modules = installed.clone();
        for (id, look) in looks.as_object().unwrap() {
            let mut manifest = installed.get(id).unwrap().manifest.clone();
            manifest.insert("look".to_string(), look.clone());
            modules.insert(Module::from_manifest(manifest).unwrap());
        }
        let problems: Value = look_problems(&modules)
            .iter()
            .map(Problem::to_value)
            .collect();
        assert_eq!(problems, expected, "{looks}");
    }
}

#[test]
fn shaders() {
    for (shader, expected) in answers("shader") {
        let problems = shader_problems(list(&shader["params"]), shader["wgsl"].as_str().unwrap());
        assert_eq!(json!(problems), expected, "{shader}");
    }
}

#[test]
fn values_of_shaders() {
    for (input, expected) in answers("shaderValues") {
        let problems = shader_value_problems(list(&input["params"]), &input["values"]);
        assert_eq!(json!(problems), expected, "{input}");
    }
}
