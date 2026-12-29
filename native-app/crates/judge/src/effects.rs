//! The answers about what the effects of a project do, in the judge's shape.

use anyhow::Result;
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_core::sound::{
    Compressor, Filter, FilterKind, Measured, Stage, denoise_media, limiter_ceiling_db,
    track_stages,
};

use crate::frames::timeline_of;
use crate::sounds::{decode, numbers};

const RATE: f64 = 48_000.0;

pub fn stages(project: &Value, envelopes: Option<&Value>) -> Result<Value> {
    let timeline = timeline_of(project)?;
    let project = timeline.project();
    let noise = envelopes.map(decode).transpose()?.map(|envelopes| {
        let measured = Measured::of(&timeline, &|media| envelopes.get(media).cloned());
        measured.noise_db
    });
    let tracks = project.tracks.iter().map(|track| {
        let noise_db = noise.as_ref().and_then(|noise| noise.get(&track.id));
        let stages = track_stages(track, noise_db.copied()).into_iter();
        let stages = stages.map(|stage| describe(stage, noise.is_some()));
        json!({ "track": track.id, "stages": stages.collect::<Vec<_>>() })
    });
    Ok(json!({
        "media": denoise_media(project),
        "ceilingDb": limiter_ceiling_db(project).map(number),
        "tracks": tracks.collect::<Vec<_>>(),
    }))
}

fn describe(stage: Stage, is_measured: bool) -> Value {
    match stage {
        Stage::Filter(filter) => json!({
            "kind": "biquad",
            "type": name_of(filter.kind),
            "freq": number(filter.hz),
            "q": number(filter.q),
            "gainDb": number(filter.gain_db),
        }),
        Stage::Compressor(Compressor {
            threshold_db,
            ratio,
            attack_ms,
            release_ms,
            makeup_db,
        }) => json!({
            "kind": "compressor",
            "thresholdDb": number(threshold_db),
            "ratio": number(ratio),
            "attackMs": number(attack_ms),
            "releaseMs": number(release_ms),
            "makeupDb": number(makeup_db),
        }),
        Stage::Denoise(denoise) => {
            let mut answer = json!({ "kind": "denoise", "amount": number(denoise.amount) });
            if is_measured {
                answer["floorDb"] = number(denoise.floor_db);
            }
            answer
        }
    }
}

fn name_of(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::LowCut => "highpass",
        FilterKind::HighCut => "lowpass",
        FilterKind::LowShelf => "lowshelf",
        FilterKind::Bell => "peaking",
        FilterKind::HighShelf => "highshelf",
    }
}

pub fn responses(project: &Value, hz: &Value, levels: &Value) -> Result<Value> {
    let timeline = timeline_of(project)?;
    let (hz, levels) = (numbers(hz)?, numbers(levels)?);
    let tracks = timeline.project().tracks.iter().map(|track| {
        let stages = track_stages(track, None);
        let filters: Vec<Filter> = stages.iter().filter_map(as_filter).collect();
        let response = |hz: &f64| {
            let parts = filters.iter().map(|filter| filter.response_db(RATE, *hz));
            number(parts.fold(0.0, |sum, part| sum + part))
        };
        let compressors = stages.iter().filter_map(as_compressor);
        let curves = compressors.map(|compressor| {
            let curve = levels.iter().map(|level| compressor.level_db(*level));
            curve.map(number).collect::<Vec<_>>()
        });
        json!({
            "track": track.id,
            "filters": hz.iter().map(response).collect::<Vec<_>>(),
            "compressors": curves.collect::<Vec<_>>(),
        })
    });
    Ok(tracks.collect())
}

fn as_filter(stage: &Stage) -> Option<Filter> {
    match stage {
        Stage::Filter(filter) => Some(*filter),
        _ => None,
    }
}

fn as_compressor(stage: &Stage) -> Option<Compressor> {
    match stage {
        Stage::Compressor(compressor) => Some(*compressor),
        _ => None,
    }
}
