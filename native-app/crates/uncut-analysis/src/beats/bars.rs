//! Where the bars of a music begin, and where it drops.

use serde_json::Value;
use uncut_compat::number::round;

const BEATS_IN_BAR: usize = 4;
const TWO_BARS: usize = 2 * BEATS_IN_BAR;
/// Fewer have no drop.
const LEAST_BEATS: usize = 16;
/// A drop by level: its two bars are this much louder than the two before,
const LEVEL_RISE: f64 = 2.0;
/// its beat is this much louder than the two before, which makes it a step and no ramp,
const LEVEL_STEP: f64 = 1.5;
/// and its bar has this share of the loudest one.
const LOUD_SHARE: f64 = 0.6;
const LEAST_LEVEL: f64 = 0.01;
/// A drop by onsets has this many times more of them after it.
const ONSET_RISE: f64 = 1.5;
const LEAST_ONSETS: f64 = 0.5;

/// Where the kick and the bass set in. Of several the one with the largest rise, as rounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    /// In the media.
    pub seconds: f64,
    /// How many times louder the two bars after it are than the two before.
    pub rise: f64,
    /// Its index among the beats.
    pub beat: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bars {
    /// The first beat that begins a bar. So does every fourth after it.
    pub first: usize,
    pub drop: Option<Drop>,
}

struct Onset {
    seconds: f64,
    strength: f64,
}

/// Reads the bars out of a result of the beats analysis.
pub fn bars_of(result: &Value) -> Bars {
    let beats = numbers(&result["beats"]);
    let onsets = result["onsets"].as_array().into_iter().flatten();
    let onsets: Vec<_> = onsets
        .filter_map(|onset| {
            Some(Onset {
                seconds: onset["t"].as_f64()?,
                strength: onset["strength"].as_f64()?,
            })
        })
        .collect();
    let bpm = result["bpm"].as_f64().filter(|bpm| *bpm > 0.0);
    let reach = bpm.map_or(0.1, |bpm| 60.0 / bpm / 4.0);
    let first = strongest_phase(&beats, &onsets, reach);
    let levels = numbers(&result["beatLevels"]);
    let drop = match beats.len() {
        ..LEAST_BEATS => None,
        count if levels.len() == count => drop_by_level(&beats, &levels),
        _ => drop_by_onsets(&beats, first, &onsets),
    };
    Bars {
        first: drop.map_or(first, |drop| drop.beat % BEATS_IN_BAR),
        drop,
    }
}

fn numbers(list: &Value) -> Vec<f64> {
    let list = list.as_array().into_iter().flatten();
    list.filter_map(Value::as_f64).collect()
}

/// Bars begin on the beats that have the most onsets near them.
fn strongest_phase(beats: &[f64], onsets: &[Onset], reach: f64) -> usize {
    let weight = |beat: &f64| -> f64 {
        let near = onsets
            .iter()
            .filter(|onset| (onset.seconds - beat).abs() <= reach);
        near.map(|onset| onset.strength)
            .fold(0.0, |sum, strength| sum + strength)
    };
    let weights: Vec<_> = beats.iter().map(weight).collect();
    let mut best = (0, -1.0);
    for phase in 0..BEATS_IN_BAR {
        let on_phase = weights.iter().skip(phase).step_by(BEATS_IN_BAR);
        let sum = on_phase.fold(0.0, |sum, weight| sum + weight);
        if sum > best.1 {
            best = (phase, sum);
        }
    }
    best.0
}

fn mean(levels: &[f64]) -> f64 {
    let sum = levels.iter().fold(0.0, |sum, level| sum + level);
    if levels.is_empty() {
        0.0
    } else {
        sum / levels.len() as f64
    }
}

fn drop_by_level(beats: &[f64], levels: &[f64]) -> Option<Drop> {
    let bars: Vec<_> = levels.windows(BEATS_IN_BAR).map(mean).collect();
    let loudest = bars.iter().copied().fold(0.0, f64::max);
    let mut best: Option<Drop> = None;
    for (beat, bar) in bars.iter().enumerate().skip(TWO_BARS) {
        let end = levels.len().min(beat + TWO_BARS);
        let before = mean(&levels[beat - TWO_BARS..beat]);
        let rise = mean(&levels[beat..end]) / before.max(LEAST_LEVEL);
        let step = levels[beat] / mean(&levels[beat - 2..beat]).max(LEAST_LEVEL);
        let is_drop = rise >= LEVEL_RISE && step >= LEVEL_STEP && *bar >= LOUD_SHARE * loudest;
        if is_drop && best.is_none_or(|best| rise > best.rise) {
            best = Some(Drop::new(beats, beat, rise));
        }
    }
    best
}

fn drop_by_onsets(beats: &[f64], first: usize, onsets: &[Onset]) -> Option<Drop> {
    let energy = |from: f64, to: f64| {
        let between = onsets
            .iter()
            .filter(|onset| onset.seconds >= from && onset.seconds < to);
        between.fold(0.0, |sum, onset| sum + onset.strength)
    };
    let mut best: Option<Drop> = None;
    let last = beats.len() - TWO_BARS;
    for beat in (first + TWO_BARS..=last).step_by(BEATS_IN_BAR) {
        let end = beats.get(beat + TWO_BARS).copied().unwrap_or(f64::INFINITY);
        let before = energy(beats[beat - TWO_BARS], beats[beat]);
        let rise = energy(beats[beat], end) / before.max(LEAST_ONSETS);
        if rise >= ONSET_RISE && best.is_none_or(|best| rise > best.rise) {
            best = Some(Drop::new(beats, beat, rise));
        }
    }
    best
}

impl Drop {
    fn new(beats: &[f64], beat: usize, rise: f64) -> Self {
        Self {
            seconds: beats[beat],
            rise: round(rise * 10.0) / 10.0,
            beat,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn music(levels: &[f64]) -> Value {
        let beats: Vec<_> = (0..levels.len()).map(|beat| beat as f64 * 0.5).collect();
        json!({ "hasAudio": true, "bpm": 120, "beats": beats, "beatLevels": levels, "onsets": [] })
    }

    #[test]
    fn a_step_up_is_a_drop_and_a_ramp_is_none() {
        let step: Vec<_> = (0..32)
            .map(|beat| if beat < 17 { 0.2 } else { 0.9 })
            .collect();
        let bars = bars_of(&music(&step));
        let drop = Drop {
            seconds: 8.5,
            rise: 4.5,
            beat: 17,
        };
        assert_eq!(
            bars,
            Bars {
                first: 1,
                drop: Some(drop)
            }
        );
        let ramp: Vec<_> = (0..32).map(|beat| f64::from(beat) / 32.0).collect();
        assert_eq!(bars_of(&music(&ramp)).drop, None);
        assert_eq!(bars_of(&json!({ "hasAudio": false })), Bars::default());
    }

    #[test]
    fn without_levels_the_onsets_tell() {
        let beats: Vec<_> = (0..32).map(|beat| f64::from(beat) * 0.5).collect();
        let onsets: Vec<_> = (0..32)
            .map(|beat| {
                let strength = if beat % 4 == 2 { 1.0 } else { 0.1 };
                let is_busy = beat >= 18;
                json!({ "t": f64::from(beat) * 0.5, "strength": strength * if is_busy { 1.0 } else { 0.3 } })
            })
            .collect();
        let bars = bars_of(&json!({ "bpm": 120, "beats": beats, "onsets": onsets }));
        assert_eq!((bars.first, bars.drop.map(|drop| drop.beat)), (2, Some(18)));
    }
}
