use serde_json::{Map, Value};
use uncut_compat::json;

use crate::module::{Module, Modules};
use crate::problem::Problem;

/// What a manifest's schema can't check across modules: the moves of every text look are installed
/// and take the params the look gives them, and the looks it adds are installed.
pub fn look_problems(modules: &Modules) -> Vec<Problem> {
    let mut problems = Vec::new();
    for module in modules.iter() {
        let Some(look) = module.manifest.get("look").and_then(Value::as_object) else {
            continue;
        };
        if let Some(moves) = look.get("animation").and_then(Value::as_object) {
            check_moves(module, moves, modules, &mut problems);
        }
        if let Some(others) = look.get("with").and_then(Value::as_array) {
            check_other_looks(module, others, modules, &mut problems);
        }
    }
    problems
}

fn check_moves(
    module: &Module,
    moves: &Map<String, Value>,
    modules: &Modules,
    problems: &mut Vec<Problem>,
) {
    for (slot, animation) in moves {
        let path = format!("/{}/look/animation/{slot}", module.id);
        let id = animation.get("module");
        let Some(target) = id.and_then(Value::as_str).and_then(|id| modules.get(id)) else {
            let message = format!("move \"{}\" is not installed", shown(id));
            problems.push(Problem::new("unknown-module", path, message));
            continue;
        };
        if target.kind != "move" {
            let message = format!(
                "module \"{}\" is a {}, expected move",
                target.id, target.kind
            );
            problems.push(Problem::new("module-kind", path, message));
            continue;
        }
        if let (Some(schema), Some(params)) = (&target.params, animation.get("params")) {
            for issue in schema.issues(params) {
                let message = format!("{}: {}", target.id, issue.message);
                let path = format!("{path}/params{}", issue.path);
                problems.push(Problem::new("params", path, message));
            }
        }
    }
}

fn check_other_looks(
    module: &Module,
    others: &[Value],
    modules: &Modules,
    problems: &mut Vec<Problem>,
) {
    for (index, other) in others.iter().enumerate() {
        let id = other.get("look");
        let found = id.and_then(Value::as_str).and_then(|id| modules.get(id));
        if found.is_none_or(|found| found.kind != "text-style") {
            let path = format!("/{}/look/with/{index}", module.id);
            let message = format!("text style \"{}\" is not installed", shown(id));
            problems.push(Problem::new("unknown-module", path, message));
        }
    }
}

fn shown(id: Option<&Value>) -> String {
    id.map_or_else(|| "undefined".to_string(), json::to_text)
}
