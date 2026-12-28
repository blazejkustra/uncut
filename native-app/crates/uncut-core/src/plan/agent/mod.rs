//! The ops of an agent that stand for several plain ones, written out as those, and the refusals
//! that tell it how to do better.

mod arrange;
mod device_frame;
mod fixes;
mod placement;
mod shaders;
mod shapes;
mod subject;
mod texts;

use std::sync::Arc;

use serde_json::Value;
use uncut_compat::number::to_text;
use uncut_model::{Id, JsonField, Object, Op, Project};

pub use arrange::expand_arrange;
pub use device_frame::expand_device_frames;
pub use fixes::{FixedProblem, project_diff, refusal_fixes};
pub use placement::{Placed, PlacementNote, expand_placement};
pub use shaders::{ShaderDef, expand_shaders};
pub use shapes::{op_shape, shape_hint, unknown_op};
pub use subject::{PlanLook, expand_subjects};
pub use texts::expand_texts;

use super::insert_text::PluginLooks;
use super::pairs::with_sound_pairs;
use crate::Actor;
use crate::captions::expand_captions;
use crate::edit::apply_unchecked_by;

/// Plain ops for `insert_device_frame`, `insert_text`, `edit_captions`, `put_on_main`, `detach_audio`, `set_speed`,
/// `replace_range`, `zoom_to`, `place_item` and a transition with `allowTrim`. New clips get their sound on an audio track.
/// Others are left as they are: what an edit makes of them is checked when it's applied.
pub fn expand_ops(
    project: &Arc<Project>,
    ops: &[Value],
    plugins: &PluginLooks,
) -> Result<Placed, String> {
    let framed = expand_device_frames(project, ops)?;
    let texts = expand_texts(project, &framed, plugins)?;
    let captioned = expand_captions(project, &texts)?;
    let arranged = expand_arrange(project, &captioned)?;
    let mut placed = expand_placement(project, &arranged)?;
    placed.ops = with_pairs(project, placed.ops, &new_clips(ops));
    Ok(placed)
}

/// Sounds for the clips that these ops insert, when all of them can be read.
pub fn with_pairs(project: &Arc<Project>, mut ops: Vec<Value>, clips: &[Id]) -> Vec<Value> {
    let Some(read) = read_ops(&ops) else {
        return ops;
    };
    let count = read.len();
    let paired = with_sound_pairs(project, read, clips);
    ops.extend(paired[count..].iter().map(JsonField::to_value));
    ops
}

/// The clips that ops of an agent add to the timeline.
pub fn new_clips(ops: &[Value]) -> Vec<Id> {
    let clip_of = |op: &Value| {
        let adds = matches!(op["op"].as_str()?, "insert_item" | "place_item");
        let is_clip = op["item"]["type"] == "clip";
        let id = op["item"]["id"].as_str()?;
        (adds && is_clip).then(|| id.to_owned())
    };
    ops.iter().filter_map(clip_of).collect()
}

fn read_ops(ops: &[Value]) -> Option<Vec<Op>> {
    let ops = ops.iter().map(|op| Op::from_value(op.clone()).ok());
    ops.collect()
}

/// The project after ops that nothing has checked. As it was when they can't be applied.
pub fn project_after(project: &Arc<Project>, ops: &[Value]) -> Arc<Project> {
    let after = || {
        let ops = read_ops(ops).filter(|ops| !ops.is_empty())?;
        apply_unchecked_by(Actor::Agent, project, &ops).ok()
    };
    after().unwrap_or_else(|| Arc::clone(project))
}

/// The fields of an op that aren't among these, as a refusal.
fn check_fields(op: &Object, known: &[&str]) -> Result<(), String> {
    let mut unknown = op
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .peekable();
    if unknown.peek().is_none() {
        return Ok(());
    }
    let unknown: Vec<_> = unknown.map(String::as_str).collect();
    Err(format!("unknown field {}.", unknown.join(", ")))
}

/// A number that is whole.
fn whole(value: &Value) -> Option<f64> {
    value.as_f64().filter(|number| number.fract() == 0.0)
}

/// A field that has to be a text when it's there.
fn optional_text<'a>(op: &'a Object, key: &str, must: &str) -> Result<Option<&'a str>, String> {
    let Some(value) = op.get(key) else {
        return Ok(None);
    };
    let text = value
        .as_str()
        .ok_or_else(|| format!("{key} must be {must}."))?;
    Ok(Some(text))
}

/// "1 frame", "2 frames"
fn frames(count: f64) -> String {
    let s = if count == 1.0 { "" } else { "s" };
    format!("{} frame{s}", to_text(count))
}

/// An op of an agent that is the wrong shape or can't be done.
fn at_op(index: usize, name: &str, why: String) -> String {
    format!("ops[{index}] ({name}): {why}")
}
