//! The ops of an agent, and what it hears about them.

use anyhow::{Context, Result};
use serde_json::{Value, json};
use uncut_core::plan::PluginLooks;
use uncut_core::plan::agent::{
    FixedProblem, PlacementNote, expand_ops, project_after, project_diff, refusal_fixes,
    shape_hint, unknown_op,
};
use uncut_model::timeline::timeline_problems;

use super::Planner;
use super::done::{by_agent, order};
use super::input::Gesture;

pub const ANSWERS: &[(&str, Planner)] = &[
    ("plan.expand", expand),
    ("plan.fixes", fixes),
    ("plan.difference", |g| {
        let before = g.desk.project();
        Ok(project_diff(before, &project_after(before, ops(g)?)))
    }),
    ("plan.shapes", |g| {
        let texts = g.ids("texts")?;
        Ok(json!({
            "hint": shape_hint(texts.iter().map(String::as_str)),
            "unknown": unknown_op(ops(g)?),
        }))
    }),
];

fn ops<'a>(g: &Gesture<'a>) -> Result<&'a [Value]> {
    let ops = g.input["ops"].as_array();
    Ok(ops.context("ops is a list")?)
}

fn fixes(g: &Gesture) -> Result<Value> {
    let project = g.desk.project();
    let problems = timeline_problems(&project_after(project, ops(g)?));
    let fixed = refusal_fixes(project, ops(g)?, &problems);
    Ok(fixed.iter().map(FixedProblem::to_value).collect())
}

fn expand(g: &Gesture) -> Result<Value> {
    let looks = g.input["looks"].as_object().into_iter().flatten();
    let looks: PluginLooks = looks.map(|(id, look)| (id.clone(), look.clone())).collect();
    let placed = match expand_ops(g.desk.project(), ops(g)?, &looks) {
        Ok(placed) => placed,
        Err(problem) => return Ok(json!({ "problem": problem })),
    };
    let mut answer = json!({
        "notes": placed.notes.iter().map(PlacementNote::to_value).collect::<Value>(),
    });
    if !placed.ops.is_empty() {
        answer["order"] = order(&placed.ops);
        answer["done"] = by_agent(g, &placed.ops)?;
    }
    answer["ops"] = placed.ops.into();
    Ok(answer)
}
