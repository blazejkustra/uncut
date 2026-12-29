//! Speed, ramps and clips played backwards.

use anyhow::Result;
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_core::plan::{RAMP_PRESETS, Ramp, RampPreset, Retime, Spot, ramp_part, taken_in};
use uncut_model::{Item, JsonField, SpeedKey};

use super::Planner;
use super::hand::overlays;
use super::input::{self, Gesture, numbers, read};
use super::shown::show;

pub const PLANNERS: &[(&str, Planner)] = &[
    ("speed.set", |g| {
        let pitch = g.input["keepPitch"].as_bool();
        let retimed = g.desk.set_speed(g.item()?, g.number("speed")?, pitch);
        show(g, retimed.map(|retimed| with_overlays(g, retimed)))
    }),
    ("speed.ramp", ramp),
    ("speed.reverse", |g| {
        show(g, g.desk.set_reverse(g.item()?, g.is("on")))
    }),
    ("speed.maths", maths),
    ("speed.presets", |g| {
        let duration = g.number("duration")?;
        let preset = |preset: &RampPreset| json!({ "id": preset.id, "label": preset.label, "keys": keys(&preset.keys(duration)) });
        Ok(RAMP_PRESETS.iter().map(preset).collect())
    }),
    ("speed.limits", limits),
];

fn with_overlays(g: &Gesture, retimed: Retime) -> Retime {
    Retime {
        plan: overlays(g, retimed.plan),
        ..retimed
    }
}

fn keys(keys: &[SpeedKey]) -> Value {
    keys.iter().map(JsonField::to_value).collect()
}

fn ramp(g: &Gesture) -> Result<Value> {
    let given = &g.input["ramp"];
    let keys: Vec<SpeedKey>;
    let ramp = match given {
        Value::Null => Ramp::None,
        Value::String(preset) => Ramp::Preset(preset),
        given => {
            keys = read(given)?;
            Ramp::Keys(&keys)
        }
    };
    let retimed = g.desk.set_ramp(g.item()?, ramp);
    show(g, retimed.map(|retimed| with_overlays(g, retimed)))
}

fn maths(g: &Gesture) -> Result<Value> {
    let item: Item = g.read("item")?;
    let at = numbers(g.input, "at")?.into_iter().map(|local| {
        json!({
            "speed": number(item.speed_at(local)),
            "source": number(item.source_frames(local)),
            "local": number(item.local_frame(local)),
            "whole": number(taken_in(&item, local)),
        })
    });
    let part = &g.input["part"];
    let (from, duration) = (
        input::number(part, "from")?,
        input::number(part, "duration")?,
    );
    let of_item = item.speed_keys.as_deref().unwrap_or_default();
    Ok(json!({
        "at": at.collect::<Value>(),
        "part": keys(&ramp_part(of_item, from, duration)),
        "preset": RampPreset::of(of_item, item.duration).map(|preset| preset.id),
    }))
}

fn limits(g: &Gesture) -> Result<Value> {
    let seconds = numbers(g.input, "seconds")?;
    let of_item = |spot: Spot| {
        let at = |seconds: &f64| number(g.desk.local_at_seconds(&spot, *seconds));
        let has_media = spot.item.media.is_some();
        let locals = seconds.iter().filter(|_| has_media).map(at);
        json!({
            "reverse": g.desk.reverse_problem(spot.item),
            "ramp": g.desk.ramp_problem(spot.item),
            "locals": locals.collect::<Value>(),
        })
    };
    Ok(g.desk.spots().map(of_item).collect())
}
