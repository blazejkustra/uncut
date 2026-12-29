//! The answers about what a project looks like at a frame, in the judge's shape.

use std::sync::Arc;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_core::clip_box::ClipBox;
use uncut_core::moves::{Motion, WordStyle};
use uncut_core::transition::{Reveal, RevealShape, TransitionEffect};
use uncut_core::{Layout, Timeline, Visual, flatten_sequences};
use uncut_model::timeline::{main_end, project_duration};
use uncut_model::{Canvas, JsonField, Project, Track};

/// What a visual and its motion leave out, and the value that stands for.
const RESTING_VALUES: [(&str, i64); 4] = [("blur", 0), ("shift", 0), ("shiftY", 0), ("zoom", 1)];
const RESTING_MOTION: [(&str, i64); 7] = [
    ("dx", 0),
    ("dy", 0),
    ("blur", 0),
    ("rotate", 0),
    ("reveal", 1),
    ("scale", 1),
    ("fade", 1),
];

/// An answer about visuals with every value that is left out at rest. One side may be a rounding
/// error away from rest where the other has reached it. The answer of `visualsAt`, or a look of an
/// editing session.
pub fn with_resting_values(answer: &Value) -> Value {
    let mut answer = answer.clone();
    for key in ["ok", "visualsAt"] {
        if let Some(frames) = answer.get_mut(key).and_then(Value::as_array_mut) {
            frames.iter_mut().for_each(fill_frame);
        }
    }
    answer
}

fn fill_frame(frame: &mut Value) {
    let visuals = frame.get_mut("visuals").and_then(Value::as_array_mut);
    for visual in visuals.into_iter().flatten() {
        fill(visual, &RESTING_VALUES);
        if let Some(motion) = visual.get_mut("motion") {
            fill(motion, &RESTING_MOTION);
        }
    }
}

fn fill(object: &mut Value, resting: &[(&str, i64)]) {
    let Some(object) = object.as_object_mut() else {
        return;
    };
    for (key, value) in resting {
        object.entry(*key).or_insert_with(|| Value::from(*value));
    }
}

/// Reads the tracks only: a case may give nothing else.
pub fn layout(project: &Value) -> Result<Value> {
    let tracks = project.get("tracks").cloned().unwrap_or_default();
    let tracks = Vec::<Arc<Track>>::from_value(tracks)?;
    let layout = Layout::new(&tracks);
    let mut starts = Map::new();
    for (index, track) in tracks.iter().enumerate() {
        for (item, start) in track.items.iter().zip(layout.starts(index)) {
            starts.insert(item.id.clone(), number(*start));
        }
    }
    let end = project_duration(&tracks);
    let canvas = Canvas::new(1.0, 1.0, 1.0);
    let project = Project::new(String::new(), String::new(), canvas, Vec::new(), tracks);
    Ok(json!({
        "starts": starts,
        "duration": number(layout.duration),
        "end": number(end),
        "mainEnd": number(main_end(&project)),
    }))
}

/// The project with what its sequences play in their place.
pub fn flatten(project: &Value) -> Result<Value> {
    let project = Arc::new(Project::from_value(project.clone())?);
    let flat = flatten_sequences(&project);
    let flat = flat.map_err(|refused| anyhow::anyhow!(refused.message))?;
    Ok(flat.to_value())
}

/// The project as it plays.
pub fn timeline_of(project: &Value) -> Result<Timeline> {
    let project = Arc::new(Project::from_value(project.clone())?);
    Ok(Timeline::new(&project))
}

pub fn visuals_at(project: &Value, frames: &Value) -> Result<Value> {
    let timeline = timeline_of(project)?;
    let project = timeline.project();
    let frames = frames.as_array().context("frames is a list")?;
    let answers = frames.iter().map(|frame| {
        let at = frame.as_f64().context("a frame is a number")?;
        let visuals = timeline.visuals_at(at);
        let visuals: Vec<_> = visuals
            .iter()
            .map(|visual| describe(project, visual))
            .collect();
        Ok(json!({ "frame": frame, "visuals": visuals }))
    });
    answers.collect()
}

fn describe(project: &Project, visual: &Visual) -> Value {
    let is_stored = project
        .tracks
        .iter()
        .flat_map(|track| &track.items)
        .any(|item| Arc::ptr_eq(item, &visual.item));
    let mut answer = Fields::default();
    answer.set("item", Value::from(visual.item.id.as_str()));
    answer.set("track", Value::from(visual.track.id.as_str()));
    answer.set("opacity", number(visual.opacity));
    answer.set("motion", motion(&visual.motion));
    answer.set("source", number(visual.source));
    add_cut(&mut answer, &visual.cut);
    if let Some(clip_box) = &visual.clip_box {
        answer.set("box", box_value(clip_box));
    }
    if !is_stored {
        answer.set("drawn", visual.item.to_value());
    }
    answer.into()
}

/// An object whose fields are left out where the TypeScript app leaves them out.
#[derive(Default)]
struct Fields(Map<String, Value>);

impl Fields {
    fn set(&mut self, key: &str, value: Value) {
        self.0.insert(key.to_owned(), value);
    }

    fn set_unless(&mut self, key: &str, value: f64, unchanged: f64) {
        if value != unchanged {
            self.set(key, number(value));
        }
    }

    fn set_some(&mut self, key: &str, value: Option<f64>) {
        if let Some(value) = value {
            self.set(key, number(value));
        }
    }
}

impl From<Fields> for Value {
    fn from(fields: Fields) -> Self {
        Self::Object(fields.0)
    }
}

fn motion(motion: &Motion) -> Value {
    let mut fields = Fields::default();
    fields.set_unless("dx", motion.dx, 0.0);
    fields.set_unless("dy", motion.dy, 0.0);
    fields.set_unless("reveal", motion.reveal, 1.0);
    fields.set_unless("scale", motion.scale, 1.0);
    if motion.keyed_x.is_some() || motion.keyed_y.is_some() {
        let mut keyed = Fields::default();
        keyed.set_some("x", motion.keyed_x);
        keyed.set_some("y", motion.keyed_y);
        fields.set("keyed", keyed.into());
    }
    if let Some(words) = &motion.words {
        let progress = words.progress.iter().copied().map(number);
        fields.set("words", progress.collect());
        let style = match words.style {
            WordStyle::Pop => "pop",
            WordStyle::Fade => "fade",
            WordStyle::Rise => "rise",
        };
        fields.set("wordStyle", Value::from(style));
    }
    if let Some(characters) = motion.characters {
        fields.set("chars", Value::from(characters));
    }
    fields.set_some("blur", motion.blur);
    fields.set_some("rotate", motion.rotate);
    fields.set_unless("fade", motion.fade, 1.0);
    fields.into()
}

fn add_cut(fields: &mut Fields, cut: &TransitionEffect) {
    if let Some(Reveal { shape, share }) = cut.reveal {
        let share = number(share);
        match shape {
            RevealShape::Wipe => fields.set("wipe", share),
            RevealShape::Iris => fields.set("iris", share),
            shape => fields.set("mask", json!({ "shape": mask_name(shape), "p": share })),
        }
    }
    fields.set_unless("shift", cut.shift_x, 0.0);
    fields.set_unless("shiftY", cut.shift_y, 0.0);
    fields.set_unless("zoom", cut.zoom, 1.0);
    fields.set_unless("blur", cut.blur, 0.0);
}

fn mask_name(shape: RevealShape) -> &'static str {
    match shape {
        RevealShape::Wipe => "wipe",
        RevealShape::Iris => "iris",
        RevealShape::WipeLeft => "wipe-left",
        RevealShape::WipeUp => "wipe-up",
        RevealShape::WipeDown => "wipe-down",
        RevealShape::CircleClose => "circle-close",
        RevealShape::Split => "split-v",
        RevealShape::SplitHorizontal => "split-h",
        RevealShape::Box => "box",
        RevealShape::Diamond => "diamond",
        RevealShape::Diagonal => "diagonal",
        RevealShape::Clock => "clock",
        RevealShape::Blinds => "blinds",
    }
}

fn box_value(clip_box: &ClipBox) -> Value {
    let (area, content) = (&clip_box.area, &clip_box.content);
    json!({
        "x": number(area.x),
        "y": number(area.y),
        "w": number(area.w),
        "h": number(area.h),
        "fit": clip_box.fit.to_value(),
        "scale": number(clip_box.scale),
        "opacity": number(clip_box.opacity),
        "radius": number(clip_box.radius),
        "content": {
            "x": number(content.x),
            "y": number(content.y),
            "w": number(content.w),
            "h": number(content.h),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_out_counts_as_its_resting_value() {
        let answer = json!({ "ok": [{ "frame": 0, "visuals": [{ "motion": { "dx": 4 } }] }] });
        let filled = with_resting_values(&answer);
        let visual = &filled["ok"][0]["visuals"][0];
        assert_eq!(visual["zoom"], 1);
        assert_eq!(visual["motion"]["dx"], 4);
        assert_eq!(visual["motion"]["dy"], 0);
    }

    #[test]
    fn a_look_of_a_session_is_filled_too() {
        let look =
            json!({ "layout": {}, "visualsAt": [{ "frame": 0, "visuals": [{ "motion": {} }] }] });
        let filled = with_resting_values(&look);
        assert_eq!(filled["visualsAt"][0]["visuals"][0]["motion"]["dy"], 0);
        assert_eq!(filled["layout"], json!({}));
    }

    #[test]
    fn a_refusal_stays_as_it_is() {
        let refusal = json!({ "refused": { "kind": "edit" } });
        assert_eq!(with_resting_values(&refusal), refusal);
    }
}
