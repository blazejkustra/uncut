use std::sync::Arc;

use serde_json::Value;
use uncut_model::{JsonField, Object, Op, Project, RampEase, SpeedKey};

use super::{at_op, check_fields, optional_text, project_after, whole};
use crate::Actor;
use crate::arrange::taken_ids;
use crate::clip_box::Rect;
use crate::edit::apply_unchecked_by;
use crate::plan::desk::Desk;
use crate::plan::detach::DetachTo;
use crate::plan::replace::Replacement;
use crate::plan::speed::Ramp;
use crate::plan::zooms::ZoomTimes;

/// Plain ops for each `put_on_main`, `detach_audio`, `set_speed`, `replace_range` and `zoom_to`,
/// planned on the project as the ops before it leave it.
pub fn expand_arrange(project: &Arc<Project>, ops: &[Value]) -> Result<Vec<Value>, String> {
    let mut expanded = Vec::with_capacity(ops.len());
    for (index, raw) in ops.iter().enumerate() {
        let op = raw.as_object();
        let named = op.and_then(|op| Some((op, op.get("op")?.as_str()?)));
        let known = named.and_then(|(op, name)| Some((op, name, planner(name)?)));
        let Some((op, name, (fields, plan))) = known else {
            expanded.push(raw.clone());
            continue;
        };
        let expand = || {
            check_fields(op, fields)?;
            let item = op.get("item").and_then(Value::as_str);
            let item = item.ok_or("item must be an item id.")?;
            let desk = Desk::new(project_after(project, &expanded));
            plan(&desk, item, op)
        };
        let ops = expand().map_err(|why| at_op(index, name, why))?;
        expanded.extend(ops.iter().map(JsonField::to_value));
    }
    Ok(expanded)
}

type Planner = fn(&Desk, &str, &Object) -> Result<Vec<Op>, String>;

/// The fields an op takes, and what plans it.
fn planner(name: &str) -> Option<(&'static [&'static str], Planner)> {
    match name {
        "put_on_main" => Some((&["op", "item", "frame"], put_on_main)),
        "detach_audio" => Some((&["op", "item", "id", "track"], detach_audio)),
        "set_speed" => Some((
            &["op", "item", "speed", "keepPitch", "ramp", "reverse"],
            set_speed,
        )),
        "replace_range" => Some((
            &["op", "item", "from", "to", "media", "in", "id"],
            replace_range,
        )),
        "zoom_to" => Some((
            &["op", "item", "start", "box", "into", "hold", "out"],
            zoom_to,
        )),
        _ => None,
    }
}

/// A field that has to be a frame when it's there.
fn frame(op: &Object, key: &str) -> Result<Option<f64>, String> {
    let Some(value) = op.get(key) else {
        return Ok(None);
    };
    let frame = whole(value).filter(|frame| *frame >= 0.0);
    let frame = frame.ok_or_else(|| format!("{key} must be a whole frame from 0."))?;
    Ok(Some(frame))
}

fn put_on_main(desk: &Desk, item: &str, op: &Object) -> Result<Vec<Op>, String> {
    let frame = frame(op, "frame")?;
    Ok(desk.put_on_main(item, frame)?.plan.ops)
}

fn detach_audio(desk: &Desk, item: &str, op: &Object) -> Result<Vec<Op>, String> {
    let id = optional_text(op, "id", "a string")?;
    let track = optional_text(op, "track", "a track id")?;
    let mut taken = taken_ids(desk.project());
    if let Some(id) = id.filter(|id| taken.contains(*id)) {
        return Err(format!("the id {id} is taken."));
    }
    let detached = desk.detach_audio(item, &mut taken, DetachTo { id, track })?;
    Ok(detached.plan.ops)
}

fn replace_range(desk: &Desk, item: &str, op: &Object) -> Result<Vec<Op>, String> {
    let media = op.get("media").and_then(Value::as_str);
    let media = media.ok_or("media must be a media id.")?;
    let from = frame(op, "from")?;
    let to = frame(op, "to")?;
    let media_from = frame(op, "in")?;
    let (Some(from), Some(to)) = (from, to) else {
        return Err("from and to are required (timeline frames).".to_owned());
    };
    let id = optional_text(op, "id", "a string")?;
    let replaced = desk.replace_range(&Replacement {
        item,
        from,
        to,
        media,
        media_from: media_from.unwrap_or(0.0),
        id,
    })?;
    Ok(replaced.plan.ops)
}

fn zoom_to(desk: &Desk, item: &str, op: &Object) -> Result<Vec<Op>, String> {
    let start = frame(op, "start")?.ok_or("start is required (a timeline frame).")?;
    let spot = desk.find(item).ok_or("there is no such item.")?;
    if !(spot.start..spot.end()).contains(&start) {
        return Err("start must be a frame where the item shows.".to_owned());
    }
    let side = |key: &str| op.get("box")?.get(key)?.as_f64();
    let part = side("x").zip(side("y")).zip(side("w").zip(side("h")));
    let part = part.filter(|(_, (w, h))| *w > 0.0 && *h > 0.0);
    let ((x, y), (w, h)) = part.ok_or("box must be {x, y, w, h} in canvas pixels.")?;
    let times = ZoomTimes {
        into: frame(op, "into")?,
        hold: frame(op, "hold")?,
        out: frame(op, "out")?,
    };
    Ok(desk.zoom_to(item, start, &Rect { x, y, w, h }, &times)?.ops)
}

fn set_speed(desk: &Desk, item: &str, op: &Object) -> Result<Vec<Op>, String> {
    let speed = op.get("speed");
    let ramp = op.get("ramp");
    let keep_pitch = op.get("keepPitch");
    let reverse = op.get("reverse");
    let refuse = |why: &str| Err(why.to_owned());
    if speed.is_some() && ramp.is_some() {
        return refuse("give speed or ramp, not both.");
    }
    if keep_pitch.is_some() && speed.is_none() {
        return refuse("keepPitch goes with a speed.");
    }
    if speed.is_none() && ramp.is_none() && reverse.is_none() {
        return refuse("give speed, ramp or reverse.");
    }
    if speed.is_some_and(|speed| !speed.is_number()) {
        return refuse("speed must be a number from 0.1 to 10.");
    }
    if keep_pitch.is_some_and(|keep| !keep.is_boolean()) {
        return refuse("keepPitch must be true or false.");
    }
    if reverse.is_some_and(|reverse| !reverse.is_boolean()) {
        return refuse("reverse must be true or false.");
    }
    if ramp.is_some_and(|ramp| !is_ramp(ramp)) {
        return refuse("ramp must be a preset name, keys [{frame, speed, ease?}] or null.");
    }

    let mut ops = Vec::new();
    if let Some(speed) = speed.and_then(Value::as_f64) {
        let keep_pitch = keep_pitch.and_then(Value::as_bool);
        ops = desk.set_speed(item, speed, keep_pitch)?.plan.ops;
    } else if let Some(ramp) = ramp {
        ops = match ramp {
            Value::String(preset) => desk.set_ramp(item, Ramp::Preset(preset))?,
            Value::Array(keys) => {
                let keys: Option<Vec<_>> = keys.iter().map(speed_key).collect();
                let keys = keys.unwrap_or_default();
                desk.set_ramp(item, Ramp::Keys(&keys))?
            }
            _ => desk.set_ramp(item, Ramp::None)?,
        }
        .plan
        .ops;
    }
    if let Some(reverse) = reverse.and_then(Value::as_bool) {
        let now = if ops.is_empty() {
            Arc::clone(desk.project())
        } else {
            let after = apply_unchecked_by(Actor::Agent, desk.project(), &ops);
            after.map_err(|error| error.message)?
        };
        let reversed = Desk::new(now).set_reverse(item, reverse)?;
        ops.extend(reversed.plan.ops);
    }
    Ok(ops)
}

fn is_ramp(ramp: &Value) -> bool {
    let is_key = |key: &Value| {
        let known = |field: &String| matches!(field.as_str(), "frame" | "speed" | "ease");
        key.as_object().is_some_and(|key| key.keys().all(known))
    };
    match ramp {
        Value::Null | Value::String(_) => true,
        Value::Array(keys) => keys.iter().all(is_key),
        _ => false,
    }
}

fn speed_key(key: &Value) -> Option<SpeedKey> {
    let ease = match key.get("ease") {
        Some(ease) => Some(RampEase::from_value(ease.clone()).ok()?),
        None => None,
    };
    Some(SpeedKey {
        ease,
        ..SpeedKey::new(key["frame"].as_f64()?, key["speed"].as_f64()?)
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::arrange::with_links;

    #[test]
    fn backwards_and_a_ramp_take_the_linked_sound_along() {
        let clip = |id: &str| json!({ "id": id, "type": "clip", "media": "m", "duration": 90, "link": "pair" });
        let mut heard = clip("heard");
        heard["type"] = json!("audio");
        heard["start"] = json!(0);
        let project = json!({
            "format": "uncut/0", "name": "Linked",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "Shot", "path": "m.mp4",
                "probe": { "frames": 300, "width": 1920, "height": 1080, "hasAudio": true } }],
            "tracks": [
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [clip("shot")] },
                { "id": "sound", "kind": "audio", "name": "Sound", "items": [heard] },
            ],
        });
        let project = Arc::new(Project::from_value(project).unwrap());
        for (key, value) in [("reverse", json!(true)), ("ramp", json!("hero"))] {
            let op = json!({ "op": "set_speed", "item": "shot", key: value });
            let ops = expand_arrange(&project, &[op]).unwrap();
            let ops: Vec<_> = ops
                .into_iter()
                .map(|op| Op::from_value(op).unwrap())
                .collect();
            let ops = with_links(&project, &ops).unwrap();
            let after = apply_unchecked_by(Actor::Agent, &project, &ops).unwrap();
            let item = |track: usize| after.tracks[track].items[0].to_value();
            let (shot, heard) = (item(0), item(1));
            assert!(shot.get("reverse").or(shot.get("speedKeys")).is_some());
            assert_eq!(heard["in"].as_f64(), shot["in"].as_f64().or(Some(0.0)));
            for field in ["link", "duration", "reverse", "speedKeys"] {
                assert_eq!(shot.get(field), heard.get(field), "{key}: {field}");
            }
        }
    }
}
