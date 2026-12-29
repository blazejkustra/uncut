//! The answers about what a project sounds like, in the judge's shape.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_core::sound::{self, DuckSettings, duck_media};
use uncut_core::{Audible, DuckCurve, Envelope, Timeline, duck_curves as curves_of};
use uncut_model::{Id, JsonField, Project};

use crate::frames::timeline_of;

/// The loudness of the media that have been measured. One without sound has no windows.
pub type Envelopes = HashMap<Id, Arc<Envelope>>;

pub fn numbers(list: &Value) -> Result<Vec<f64>> {
    let list = list.as_array().context("a list of numbers")?;
    let numbers = list.iter().map(Value::as_f64);
    numbers.collect::<Option<_>>().context("a number")
}

pub fn decode(envelopes: &Value) -> Result<Envelopes> {
    let envelopes = envelopes.as_object().context("envelopes by media")?;
    let decoded = envelopes.iter().map(|(media, envelope)| {
        let envelope = if envelope.is_null() {
            Envelope::new(1.0, Vec::new())
        } else {
            decode_runs(envelope)?
        };
        Ok((media.clone(), Arc::new(envelope)))
    });
    decoded.collect()
}

pub fn decode_runs(envelope: &Value) -> Result<Envelope> {
    let rate = envelope["rate"].as_f64().context("an envelope's rate")?;
    let mut db = Vec::new();
    for run in envelope["runs"].as_array().context("an envelope's runs")? {
        let run = numbers(run)?;
        let [count, level] = run[..] else {
            anyhow::bail!("a run is a count and a level");
        };
        db.resize(db.len() + count as usize, level as f32);
    }
    Ok(Envelope::new(rate, db))
}

fn ducking(timeline: &Timeline, envelopes: &Envelopes) -> HashMap<Id, DuckCurve> {
    curves_of(timeline, &|media| envelopes.get(media).cloned())
}

pub fn audible_at(project: &Value, frames: &Value, envelopes: Option<&Value>) -> Result<Value> {
    let timeline = timeline_of(project)?;
    let ducking = match envelopes {
        Some(envelopes) => ducking(&timeline, &decode(envelopes)?),
        None => HashMap::new(),
    };
    let frames = numbers(frames)?.into_iter();
    let answers = frames.map(|frame| {
        let heard = timeline.audible_at(frame, &ducking);
        let heard: Vec<_> = heard.iter().map(describe).collect();
        json!({ "frame": number(frame), "heard": heard })
    });
    Ok(answers.collect())
}

fn describe(sound: &Audible) -> Value {
    json!({
        "item": sound.item.id,
        "track": sound.track.id,
        "gain": number(sound.gain),
        "source": number(sound.source),
        "muted": sound.muted,
    })
}

pub fn output_gains(project: &Value, at: &Value) -> Result<Value> {
    let timeline = timeline_of(project)?;
    let at = at.as_array().context("a list of moments")?;
    let answers = at.iter().map(|moment| {
        let id = moment["item"].as_str().context("an item's id")?;
        let (track, item) = place_of(timeline.project(), id)?;
        let local = moment["local"].as_f64().context("a frame")?;
        let duck_db = moment["duckDb"].as_f64().unwrap_or(0.0);
        let [left, right] = timeline.output_gains(track, item, local, duck_db);
        Ok(json!({ "left": number(left), "right": number(right) }))
    });
    answers.collect()
}

fn place_of(project: &Project, id: &str) -> Result<(usize, usize)> {
    let mut tracks = project.tracks.iter().enumerate();
    let place = tracks.find_map(|(index, track)| {
        let item = track.items.iter().position(|item| item.id == id)?;
        Some((index, item))
    });
    place.with_context(|| format!("no item {id} to measure"))
}

pub fn duck_curves(project: &Value, envelopes: &Value, frames: &Value) -> Result<Value> {
    let timeline = timeline_of(project)?;
    let frames = numbers(frames)?;
    let project = timeline.project();
    let ducking = ducking(&timeline, &decode(envelopes)?);
    let ducked = project.tracks.iter().filter_map(|track| {
        let curve = ducking.get(&track.id)?;
        let note = curve.note(project, track);
        Some((track.id.clone(), describe_curve(curve, note, &frames)))
    });
    let curves: Map<_, _> = ducked.collect();
    Ok(json!({ "media": duck_media(&timeline), "curves": curves }))
}

fn describe_curve(curve: &DuckCurve, note: Option<String>, frames: &[f64]) -> Value {
    let keys = curve.keys.iter();
    let keys: Vec<_> = keys
        .map(|key| json!({ "frame": number(key.frame), "db": number(key.db) }))
        .collect();
    let at = frames.iter().map(|frame| number(curve.at(*frame)));
    json!({
        "settings": describe_settings(&curve.settings),
        "keys": keys,
        "keyTracks": curve.key_tracks,
        "missing": curve.missing,
        "note": note,
        "at": at.collect::<Vec<_>>(),
    })
}

fn describe_settings(settings: &DuckSettings) -> Value {
    let mut answer = json!({
        "under": settings.under,
        "amountDb": number(settings.amount_db),
        "attackMs": number(settings.attack_ms),
        "releaseMs": number(settings.release_ms),
    });
    if let Some(threshold) = settings.threshold_db {
        answer["thresholdDb"] = number(threshold);
    }
    answer
}

pub fn mix_note(project: &Value) -> Result<Value> {
    let project = Project::from_value(project.clone())?;
    Ok(json!(sound::mix_note(&project)))
}
