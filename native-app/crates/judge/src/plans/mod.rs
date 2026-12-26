//! The answers of the planners, in the judge's shape. A plan is also sent through the editing
//! session: its undo has to give back the same bytes, and its preview the project it makes.

mod agent;
mod done;
mod hand;
mod input;
mod questions;
mod shown;
mod speed;

use std::sync::Arc;

use anyhow::Result;
use serde_json::Value;
use uncut_model::Modules;

pub use done::plan;
pub use input::{Gesture, ids, number, numbers, text};

pub type Planner = fn(&Gesture) -> Result<Value>;

/// What answers a `plan.*` or `speed.*` function.
pub fn planner(function: &str) -> Option<Planner> {
    let tables = [
        hand::PLANNERS,
        questions::QUESTIONS,
        agent::ANSWERS,
        speed::PLANNERS,
    ];
    let mut known = tables.into_iter().flatten();
    let known = known.find(|(name, _)| *name == function);
    known.map(|(_, planner)| *planner)
}

pub fn answer(
    planner: Planner,
    modules: &Arc<Modules>,
    input: &Value,
    project: &Value,
) -> Result<Value> {
    planner(&Gesture::new(modules, input, project)?)
}
