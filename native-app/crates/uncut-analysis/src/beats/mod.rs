//! The tempo, the beats and the onsets of the first sound of a file.

mod bars;
mod params;
mod rises;
mod tempo;

use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_compat::number::round;
use uncut_media::tools::follow;

pub use self::bars::{Bars, Drop, bars_of};
use self::params::{
    FRAME_RATE, HIGHEST_WITHIN, HOP, LEAST_CLARITY, LEAST_GAP, LEAST_ONSETS, MEAN_AFTER,
    MEAN_BEFORE, ONSET_LAG, RISE, SAMPLE_RATE,
};
use self::rises::{Listener, Rises};
use self::tempo::{bpm_of, quantile, tempo_of, track_beats, vertex};
use crate::job::{AnalysisError, Job, time_limit};
use crate::loudness::{milliseconds, to_millisecond, without_sound};
use crate::messages::{duration_in, is_no_stream, out_time_in, unreadable};

const LEAST_LIMIT: Duration = Duration::from_secs(30 * 60);

/// The beats of the first sound of a file.
pub fn find_beats(path: &Path, job: &mut Job) -> Result<Value, AnalysisError> {
    let mut command = job.tools.ffmpeg_measuring(path, &[])?;
    let rate = SAMPLE_RATE.to_string();
    command.args([
        "-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1", "-ar", &rate,
    ]);
    command.args(["-f", "s16le", "-acodec", "pcm_s16le", "pipe:1"]);

    let mut listener = Listener::new();
    let mut length = None;
    let reins = job.reins(time_limit(LEAST_LIMIT, job.seconds));
    let ended = follow(
        command,
        &reins,
        &mut |bytes| listener.add(bytes),
        &mut |line| {
            length = length.or_else(|| duration_in(line));
            if let Some(seconds) = out_time_in(line) {
                job.has_reached(seconds, length);
            }
        },
    )?;
    if ended.code != 0 {
        return if is_no_stream(&ended.messages) {
            Ok(without_sound())
        } else {
            let why = unreadable("sound", ended.code, &ended.messages);
            Err(AnalysisError::Failed(why))
        };
    }
    Ok(beats_in(&listener.finish()))
}

struct Onset {
    seconds: f64,
    /// From 0 to 1, against the strong onsets of the file.
    strength: f64,
}

fn beats_in(rises: &Rises) -> Value {
    let onsets = onsets_in(&rises.all);
    let tempo = if onsets.len() >= LEAST_ONSETS {
        tempo_of(&rises.all)
    } else {
        None
    };
    let clarity = tempo.as_ref().map_or(0.0, |tempo| tempo.clarity);

    let mut result = Map::new();
    result.insert("hasAudio".to_owned(), true.into());
    result.insert("seconds".to_owned(), milliseconds(rises.seconds));
    let (bpm, beats) = match tempo.filter(|tempo| tempo.clarity >= LEAST_CLARITY) {
        None => (Value::Null, Vec::new()),
        Some(tempo) => {
            let frames = track_beats(&rises.all, tempo.period);
            let beats: Vec<f64> = frames
                .into_iter()
                .map(|frame| seconds_of(frame).max(0.0))
                .collect();
            let bpm = bpm_of(&beats, 60.0 * FRAME_RATE / tempo.period);
            (hundredths(bpm), beats)
        }
    };
    result.insert("bpm".to_owned(), bpm);
    result.insert("confidence".to_owned(), hundredths(clarity));
    let times: Value = beats.iter().map(|beat| milliseconds(*beat)).collect();
    result.insert("beats".to_owned(), times);
    let onsets = onsets
        .iter()
        .map(|onset| json!({ "t": number(onset.seconds), "strength": number(onset.strength) }));
    result.insert("onsets".to_owned(), onsets.collect());
    let levels = levels_of(&beats, &rises.low_power);
    if !levels.is_empty() {
        let levels = levels.into_iter().map(number).collect();
        result.insert("beatLevels".to_owned(), levels);
    }
    result.into()
}

fn hundredths(value: f64) -> Value {
    number(round(value * 100.0) / 100.0)
}

fn seconds_of(frame: f64) -> f64 {
    frame * HOP as f64 / SAMPLE_RATE as f64 + ONSET_LAG
}

fn frames_in(seconds: f64) -> usize {
    round(seconds * FRAME_RATE) as usize
}

/// The frames that are the highest within `reach`. Of equal ones the first counts.
fn tops_of(rises: &[f32], reach: usize) -> Vec<usize> {
    let is_top = |frame: &usize| {
        let height = rises[*frame];
        let before = &rises[frame.saturating_sub(reach)..*frame];
        let after = &rises[*frame..rises.len().min(frame + reach + 1)];
        height > 0.0
            && before.iter().all(|other| *other < height)
            && after.iter().all(|other| *other <= height)
    };
    (0..rises.len()).filter(is_top).collect()
}

/// Where sounds begin.
fn onsets_in(rises: &[f32]) -> Vec<Onset> {
    let tops = tops_of(rises, frames_in(HIGHEST_WITHIN).max(1));
    if tops.is_empty() {
        return Vec::new();
    }
    let heights: Vec<f64> = tops.iter().map(|top| f64::from(rises[*top])).collect();
    let typical = quantile(&heights, 0.95);
    let mut sums = vec![0.0; rises.len() + 1];
    for (frame, rise) in rises.iter().enumerate() {
        sums[frame + 1] = sums[frame] + f64::from(*rise);
    }

    let mut onsets = Vec::new();
    let mut last: Option<usize> = None;
    for (top, height) in tops.into_iter().zip(heights) {
        let first = top.saturating_sub(frames_in(MEAN_BEFORE));
        let end = rises.len().min(top + frames_in(MEAN_AFTER) + 1);
        let mean = (sums[end] - sums[first]) / (end - first) as f64;
        let is_close = last.is_some_and(|last| top - last < frames_in(LEAST_GAP));
        if height < mean + RISE * typical || is_close {
            continue;
        }
        last = Some(top);
        let is_inside = top > 0 && top + 1 < rises.len();
        let shift = if is_inside {
            let [before, after] = [rises[top - 1], rises[top + 1]].map(f64::from);
            vertex(before, height, after)
        } else {
            0.0
        };
        onsets.push(Onset {
            seconds: to_millisecond(seconds_of(top as f64 + shift).max(0.0)),
            strength: to_millisecond((height / typical).min(1.0)),
        });
    }
    onsets
}

/// How loud the low bands are from each beat to the next, against the loudest beat. A bass that
/// comes in and stays shows here; the rises only tell what changes.
fn levels_of(beats: &[f64], power: &[f32]) -> Vec<f64> {
    if beats.is_empty() || power.is_empty() {
        return Vec::new();
    }
    let mut gaps: Vec<f64> = beats.windows(2).map(|pair| pair[1] - pair[0]).collect();
    gaps.sort_by(f64::total_cmp);
    let period = gaps.get(gaps.len() / 2).copied().unwrap_or(0.5);
    let frame_of = |seconds: f64| {
        let frame = round((seconds - ONSET_LAG) * FRAME_RATE).max(0.0) as usize;
        frame.min(power.len())
    };
    let level = |(index, beat): (usize, &f64)| {
        let first = frame_of(*beat);
        let next = beats.get(index + 1).copied().unwrap_or(beat + period);
        let end = frame_of(next).max(first + 1).min(power.len());
        let frames = &power[first..end];
        let sum: f64 = frames.iter().map(|power| f64::from(*power)).sum();
        if frames.is_empty() {
            0.0
        } else {
            (sum / frames.len() as f64).sqrt()
        }
    };
    let levels: Vec<f64> = beats.iter().enumerate().map(level).collect();
    let loudest = levels.iter().copied().fold(0.0, f64::max);
    let share = |level: f64| {
        if loudest > 0.0 {
            to_millisecond(level / loudest)
        } else {
            0.0
        }
    };
    levels.into_iter().map(share).collect()
}

/// Whether a cached value is what this analysis finds.
pub(crate) fn is_beats(result: &Value) -> bool {
    let are_numbers = |value: &Value| {
        let values = value.as_array();
        values.is_some_and(|values| values.iter().all(Value::is_number))
    };
    let is_onset = |onset: &Value| onset["t"].is_number() && onset["strength"].is_number();
    match result["hasAudio"].as_bool() {
        None => false,
        Some(false) => true,
        Some(true) => {
            result["seconds"].is_number()
                && result
                    .get("bpm")
                    .is_some_and(|bpm| bpm.is_null() || bpm.is_number())
                && result["confidence"].is_number()
                && are_numbers(&result["beats"])
                && result.get("beatLevels").is_none_or(are_numbers)
                && result["onsets"]
                    .as_array()
                    .is_some_and(|onsets| onsets.iter().all(is_onset))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(seconds: f64, sound: impl Fn(f64) -> f64) -> Value {
        let mut listener = Listener::new();
        let count = (seconds * SAMPLE_RATE as f64) as usize;
        let bytes: Vec<u8> = (0..count)
            .map(|index| sound(index as f64 / SAMPLE_RATE as f64))
            .flat_map(|value| ((value * 32767.0) as i16).to_le_bytes())
            .collect();
        bytes.chunks(4095).for_each(|piece| listener.add(piece));
        beats_in(&listener.finish())
    }

    /// A short tone every `gap` seconds, from `first`.
    fn click(t: f64, first: f64, gap: f64) -> f64 {
        let since = (t - first).rem_euclid(gap);
        if t < first || since > 0.03 {
            return 0.0;
        }
        0.8 * (-since * 120.0).exp() * (since * std::f64::consts::TAU * 1000.0).sin()
    }

    #[test]
    fn clicks_are_beats() {
        for bpm in [90.0, 120.0, 128.0, 174.0] {
            let gap = 60.0 / bpm;
            let result = heard(20.0, |t| click(t, 0.4, gap));
            assert!((result["bpm"].as_f64().unwrap() - bpm).abs() < 0.2, "{bpm}");
            for beat in result["beats"].as_array().unwrap() {
                let from_click = (beat.as_f64().unwrap() - 0.4) / gap;
                let distance = (from_click - from_click.round()).abs() * gap;
                assert!(distance < 0.015, "{bpm}: a beat at {beat}");
            }
            assert!(is_beats(&result));
        }
    }

    #[test]
    fn silence_and_a_hum_have_no_beat() {
        for loudness in [0.0, 0.4] {
            let hum = |t: f64| loudness * (t * std::f64::consts::TAU * 220.0).sin();
            let result = heard(8.0, hum);
            assert!(result["bpm"].is_null());
            assert_eq!(result["beats"], json!([]));
            assert!(is_beats(&result));
        }
        assert!(!is_beats(&json!({ "hasAudio": true, "seconds": 1 })));
    }
}
