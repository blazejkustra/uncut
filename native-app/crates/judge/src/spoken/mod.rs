//! The answers about words: transcripts, cuts by text, captions and subtitle files.

mod captions;
mod subtitles;
mod talk;
mod transcript;

use anyhow::Result;
use serde_json::{Map, Value, json};
use uncut_core::plan::{Plan, Planned};

use crate::plans::{Gesture, Planner, plan};

/// What answers a `transcript.*` or `captions.*` function.
pub fn planner(function: &str) -> Option<Planner> {
    let tables = [transcript::ANSWERS, captions::ANSWERS, subtitles::ANSWERS];
    let mut known = tables.into_iter().flatten();
    let known = known.find(|(name, _)| *name == function);
    known.map(|(_, planner)| *planner)
}

/// A plan with the fields that `describe` adds, or the reason there is none.
fn show<T>(
    gesture: &Gesture,
    planned: Planned<T>,
    describe: impl FnOnce(T) -> (Plan, Value),
) -> Result<Value> {
    let made = match planned {
        Ok(made) => made,
        Err(problem) => return Ok(json!({ "problem": problem })),
    };
    let (made, fields) = describe(made);
    let fields = match fields {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    plan(gesture, &made, fields)
}
