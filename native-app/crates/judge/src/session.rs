use anyhow::{Context, Result};
use serde_json::Value;
use uncut_model::patch::Patch;

use crate::cases::{Case, Projects};
use crate::compare::difference;
use crate::frames::with_resting_values;
use crate::tolerance::Rule;

const STATE_KEYS: [&str; 3] = ["revision", "canUndo", "canRedo"];

/// The first difference between two editing sessions. Each side's patches build that side's own
/// project, and the projects are compared after every step.
pub fn session_difference(
    projects: &Projects,
    case: &Case,
    expected: &Value,
    actual: &Value,
    rule: Rule,
) -> Result<Option<String>> {
    let wanted = steps_of(expected).context("the case expects no steps")?;
    let given = steps_of(actual).unwrap_or_default();
    if wanted.len() != given.len() {
        return Ok(Some("/steps: a different number of steps".to_string()));
    }
    let project = projects.resolve(&case.input["project"])?;
    let mut sides = (project.clone(), project);
    for (index, (want, got)) in wanted.iter().zip(given).enumerate() {
        let path = format!("/steps/{index}");
        let is_dry = case.input["steps"][index].get("dryRun") == Some(&Value::Bool(true));
        if let Some(found) = step_difference(&mut sides, want, got, is_dry, rule, &path)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn steps_of(answer: &Value) -> Option<&[Value]> {
    answer.get("steps")?.as_array().map(Vec::as_slice)
}

fn step_difference(
    (wanted, given): &mut (Value, Value),
    want: &Value,
    got: &Value,
    is_dry: bool,
    rule: Rule,
    path: &str,
) -> Result<Option<String>> {
    if want.pointer("/refused/kind") == Some(&Value::from("malformed-op"))
        && got.get("refused").is_some()
    {
        return Ok(None);
    }
    let (Some(want_ok), Some(got_ok)) = (want.get("ok"), got.get("ok")) else {
        let (want, got) = (with_resting_values(want), with_resting_values(got));
        return Ok(difference(&want, &got, rule, path));
    };
    let state = STATE_KEYS
        .iter()
        .find_map(|key| difference(&want_ok[key], &got_ok[key], rule, &format!("{path}/{key}")));
    if state.is_some() {
        return Ok(state);
    }
    let next_wanted = apply(wanted, want_ok).context("the expected patch")?;
    let next_given = match apply(given, got_ok) {
        Ok(project) => project,
        Err(error) => return Ok(Some(format!("{path}/patch: {error:#}"))),
    };
    let found = difference(&next_wanted, &next_given, rule, &format!("{path}/project"));
    if !is_dry {
        *wanted = next_wanted;
        *given = next_given;
    }
    Ok(found)
}

fn apply(project: &Value, answer: &Value) -> Result<Value> {
    let patch = answer.get("patch").context("no patch")?;
    Ok(Patch::from_value(patch)?.apply(project.clone())?)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn case(steps: Value) -> Case {
        Case {
            id: String::new(),
            feature: String::new(),
            function: "edit.session".to_string(),
            input: json!({"project": {"n": 1, "list": [1]}, "steps": steps}),
            tolerance: String::new(),
            covers: Vec::new(),
            expect: None,
        }
    }

    fn state(patch: Value) -> Value {
        json!({"ok": {"revision": 1, "canUndo": true, "canRedo": false, "patch": patch}})
    }

    fn compared(case: &Case, expected: Value, actual: Value) -> Option<String> {
        let (expected, actual) = (json!({"steps": expected}), json!({"steps": actual}));
        let rule = Rule::default();
        session_difference(&Projects::default(), case, &expected, &actual, rule).unwrap()
    }

    #[test]
    fn different_patches_to_one_project_agree() {
        let case = case(json!([{"do": "edit"}]));
        let set = state(json!([{"p": ["list"], "v": [1, 2]}]));
        let splice = state(json!([{"p": ["list"], "s": [1, 0, [2]]}]));
        assert_eq!(compared(&case, json!([set]), json!([splice])), None);
        let other = state(json!([{"p": ["list"], "v": [2]}]));
        assert!(compared(&case, json!([set]), json!([other])).is_some());
    }

    #[test]
    fn a_dry_run_is_compared_and_dropped() {
        let case = case(json!([{"do": "edit", "dryRun": true}, {"do": "edit"}]));
        let steps = |dry: u32| {
            let dry = state(json!([{"p": ["n"], "v": dry}]));
            json!([dry, state(json!([]))])
        };
        assert_eq!(compared(&case, steps(2), steps(2)), None);
        assert!(compared(&case, steps(2), steps(3)).is_some());
    }

    #[test]
    fn a_look_leaves_out_what_is_at_rest() {
        let case = case(json!([{"do": "look", "frames": [0]}]));
        let look = |motion: Value| json!([{"visualsAt": [{"frame": 0, "visuals": [{"item": "a", "motion": motion}]}]}]);
        let compared = |actual: Value| {
            let (expected, actual) = (
                json!({"steps": look(json!({}))}),
                json!({"steps": look(actual)}),
            );
            let rule = Rule {
                absolute: 1e-9,
                ..Rule::default()
            };
            session_difference(&Projects::default(), &case, &expected, &actual, rule).unwrap()
        };
        assert_eq!(compared(json!({"dy": -3e-15})), None);
        assert!(compared(json!({"dy": 0.5})).is_some());
    }

    #[test]
    fn a_malformed_op_may_be_refused_in_any_words() {
        let case = case(json!([{"do": "edit"}]));
        let want = json!([{"refused": {"kind": "malformed-op", "message": "a", "details": []}}]);
        let refused = json!([{"refused": {"kind": "edit", "message": "b", "details": []}}]);
        assert_eq!(compared(&case, want.clone(), refused), None);
        assert!(compared(&case, want, json!([state(json!([]))])).is_some());
    }
}
