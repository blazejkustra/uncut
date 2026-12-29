//! How good a take is, from what the picture's analysis measured. All scores go from 0 to 1.
//!
//! The cache holds the measurements, so scoring can change without analysing again.

use serde_json::Value;

use crate::loudness::to_millisecond;

/// Shake of this share of the picture's width halves the steadiness.
const HALF_STEADY: f64 = 0.003;
/// Edges up to this wide are sharp. The score halves when they're `SHARP_SPAN` wider.
const SHARP_BLUR: f64 = 5.5;
const SHARP_SPAN: f64 = 3.0;

/// Blur weighs most: shake can be steadied and a dark shot lifted, a blurred one stays blurred.
const STEADY_WEIGHT: f64 = 0.3;
const SHARP_WEIGHT: f64 = 0.5;
const EXPOSURE_WEIGHT: f64 = 0.2;

pub const USUAL_STRETCH: f64 = 5.0;

/// A cut this close to the edge of a second is on it.
const EDGE: f64 = 0.05;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scores {
    /// All of them together.
    pub clean: f64,
    /// None when there was nothing to measure, such as a flat sky.
    pub steady: Option<f64>,
    pub sharp: Option<f64>,
    pub exposure: f64,
    /// How much of it is frozen.
    pub frozen: f64,
}

/// A part of a take in one shot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BestStretch {
    pub scores: Scores,
    pub start: f64,
    pub end: f64,
}

/// What a take is ranked by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankBy {
    Clean,
    Best,
    Steady,
    Sharp,
    Exposure,
}

impl RankBy {
    pub const ALL: [Self; 5] = [
        Self::Clean,
        Self::Best,
        Self::Steady,
        Self::Sharp,
        Self::Exposure,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Best => "best",
            Self::Steady => "stability",
            Self::Sharp => "sharpness",
            Self::Exposure => "exposure",
        }
    }
}

fn share_of(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

/// 1 at no distance, a half at `half`.
fn falling(distance: f64, half: f64) -> f64 {
    1.0 / (1.0 + (distance / half).powi(2))
}

fn exposure_of(brightness: f64, dark: f64, bright: f64) -> f64 {
    let level = if brightness < 0.25 {
        share_of((brightness - 0.03) / 0.22)
    } else if brightness > 0.75 {
        share_of((0.97 - brightness) / 0.22)
    } else {
        1.0
    };
    level * (1.0 - share_of((dark + bright - 0.02) / 0.4))
}

fn clean_of(steady: Option<f64>, sharp: Option<f64>, exposure: f64, frozen: f64) -> f64 {
    let parts = [
        (Some(exposure), EXPOSURE_WEIGHT),
        (steady, STEADY_WEIGHT),
        (sharp, SHARP_WEIGHT),
    ];
    let mut sum = 0.0;
    let mut weights = 0.0;
    for (score, weight) in parts {
        if let Some(score) = score {
            sum += weight * score.max(1e-6).ln();
            weights += weight;
        }
    }
    share_of((sum / weights).exp() * (1.0 - frozen))
}

fn measured(window: &Value, key: &str) -> f64 {
    window[key].as_f64().unwrap_or_default()
}

/// The scores of one second.
pub fn scores_of(window: &Value) -> Scores {
    let steady = window["jitter"].as_f64();
    let steady = steady.map(|shake| falling(shake, HALF_STEADY));
    let sharp = window["blur"].as_f64();
    let sharp = sharp.map(|blur| falling((blur - SHARP_BLUR).max(0.0), SHARP_SPAN));
    let exposure = exposure_of(
        measured(window, "brightness"),
        measured(window, "dark"),
        measured(window, "bright"),
    );
    let frozen = measured(window, "frozen");
    Scores {
        clean: to_millisecond(clean_of(steady, sharp, exposure, frozen)),
        steady: steady.map(to_millisecond),
        sharp: sharp.map(to_millisecond),
        exposure: to_millisecond(exposure),
        frozen: to_millisecond(frozen),
    }
}

/// A mean over frames.
#[derive(Default)]
struct Mean {
    sum: f64,
    frames: f64,
}

impl Mean {
    fn add(&mut self, score: Option<f64>, frames: f64) {
        if let Some(score) = score {
            self.sum += score * frames;
            self.frames += frames;
        }
    }

    fn get(&self) -> Option<f64> {
        (self.frames > 0.0).then(|| to_millisecond(self.sum / self.frames))
    }
}

/// The mean scores of a few seconds. Each counts as much as it has frames.
pub fn mean_scores(windows: &[Value]) -> Scores {
    let mut means: [Mean; 5] = Default::default();
    for window in windows {
        let scores = scores_of(window);
        let scores = [
            Some(scores.clean),
            scores.steady,
            scores.sharp,
            Some(scores.exposure),
            Some(scores.frozen),
        ];
        for (mean, score) in means.iter_mut().zip(scores) {
            mean.add(score, measured(window, "frames"));
        }
    }
    let [clean, steady, sharp, exposure, frozen] = means.map(|mean| mean.get());
    Scores {
        clean: clean.unwrap_or_default(),
        steady,
        sharp,
        exposure: exposure.unwrap_or_default(),
        frozen: frozen.unwrap_or_default(),
    }
}

fn windows_in(study: &Value) -> &[Value] {
    study["windows"].as_array().map_or(&[], Vec::as_slice)
}

fn times_in(study: &Value, key: &str) -> Vec<f64> {
    let marks = study[key].as_array().into_iter().flatten();
    marks.filter_map(|mark| mark["time"].as_f64()).collect()
}

/// From where to where each shot goes, in seconds. One that dissolves into the next ends in the
/// middle of it.
pub fn shots_in(study: &Value) -> Vec<(f64, f64)> {
    let end = measured(study, "seconds");
    let mut starts = times_in(study, "cuts");
    starts.extend(times_in(study, "dissolves"));
    starts.retain(|time| *time > 0.0 && *time < end);
    starts.push(0.0);
    starts.sort_by(f64::total_cmp);
    let ends = starts.iter().skip(1).copied().chain([end]);
    let shots = starts.iter().copied().zip(ends);
    shots.filter(|(start, end)| end > start).collect()
}

/// Where each shot but the first starts, in seconds.
pub fn shot_starts(study: &Value) -> Vec<f64> {
    let later = shots_in(study).into_iter().skip(1);
    later.map(|(start, _)| start).collect()
}

/// Which seconds can't be in one shot: `inside` has a cut or a gap in it, `before` has one where it
/// starts.
struct Breaks {
    inside: Vec<bool>,
    before: Vec<bool>,
}

fn breaks_in(study: &Value, windows: &[Value]) -> Breaks {
    let mut marks = times_in(study, "cuts");
    marks.extend(times_in(study, "drops"));
    let mut breaks = Breaks {
        inside: vec![false; windows.len()],
        before: vec![false; windows.len()],
    };
    for (index, window) in windows.iter().enumerate() {
        let (start, end) = (measured(window, "start"), measured(window, "end"));
        if index > 0 && start != measured(&windows[index - 1], "start") + 1.0 {
            breaks.before[index] = true;
        }
        for mark in &marks {
            if *mark < start - EDGE || *mark >= end - EDGE {
                continue;
            }
            if *mark <= start + EDGE {
                breaks.before[index] = true;
            } else {
                breaks.inside[index] = true;
            }
        }
    }
    breaks
}

/// The best part of a take in one shot, this many whole seconds long, or as long as fits.
pub fn best_stretch(study: &Value, seconds: f64) -> Option<BestStretch> {
    let windows = windows_in(study);
    let breaks = breaks_in(study, windows);
    let clean: Vec<f64> = windows
        .iter()
        .map(|window| scores_of(window).clean)
        .collect();
    let mut sums = vec![0.0];
    for score in &clean {
        sums.push(sums[sums.len() - 1] + score);
    }
    let longest = uncut_compat::number::round(seconds).max(1.0) as usize;
    (1..=longest.min(windows.len())).rev().find_map(|length| {
        let mut best: Option<(usize, f64)> = None;
        for first in 0..=windows.len() - length {
            let end = first + length;
            let is_broken = breaks.inside[first..end].contains(&true)
                || breaks.before[first + 1..end].contains(&true);
            let mean = (sums[end] - sums[first]) / length as f64;
            if !is_broken && best.is_none_or(|(_, highest)| mean > highest + 1e-9) {
                best = Some((first, mean));
            }
        }
        let (first, _) = best?;
        let part = &windows[first..first + length];
        Some(BestStretch {
            scores: mean_scores(part),
            start: to_millisecond(measured(&part[0], "start")),
            end: to_millisecond(measured(&part[length - 1], "end")),
        })
    })
}

/// The number a take is ranked by, the highest first. What couldn't be measured comes last.
pub fn rank(scores: &Scores, best: Option<&BestStretch>, by: RankBy) -> f64 {
    let value = match by {
        RankBy::Clean => Some(scores.clean),
        RankBy::Best => best.map(|best| best.scores.clean),
        RankBy::Steady => scores.steady,
        RankBy::Sharp => scores.sharp,
        RankBy::Exposure => Some(scores.exposure),
    };
    value.unwrap_or(-1.0)
}

/// The mean scores of a whole take.
pub fn take_scores(study: &Value) -> Scores {
    mean_scores(windows_in(study))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn second(start: u32, jitter: Value, blur: f64) -> Value {
        json!({
            "start": start, "end": start + 1, "frames": 30, "jitter": jitter, "motion": 0.1,
            "tracked": 1, "blur": blur, "brightness": 0.5, "dark": 0, "bright": 0, "frozen": 0,
        })
    }

    #[test]
    fn a_steady_sharp_take_is_clean_and_shake_halves_it() {
        let clean = scores_of(&second(0, json!(0), 5.0));
        assert_eq!(
            (clean.clean, clean.steady, clean.sharp),
            (1.0, Some(1.0), Some(1.0))
        );
        assert_eq!(scores_of(&second(0, json!(0.003), 5.0)).steady, Some(0.5));
        assert_eq!(scores_of(&second(0, json!(0), 8.5)).sharp, Some(0.5));
        assert_eq!(scores_of(&second(0, Value::Null, 5.0)).steady, None);
        assert_eq!(mean_scores(&[]), Scores::default());
    }

    #[test]
    fn the_best_stretch_stays_in_one_shot() {
        let windows: Vec<Value> = (0..10)
            .map(|start| second(start, json!(if start < 4 { 0.006 } else { 0.0 }), 5.0))
            .collect();
        let study = json!({
            "hasVideo": true, "seconds": 10, "windows": windows,
            "cuts": [{ "time": 6.5, "score": 50 }], "drops": [], "frozen": [],
        });
        let best = best_stretch(&study, 3.0).unwrap();
        assert_eq!((best.start, best.end, best.scores.clean), (7.0, 10.0, 1.0));
        let long = best_stretch(&study, 9.0).unwrap();
        assert_eq!((long.start, long.end), (0.0, 6.0));
        assert_eq!(shots_in(&study), [(0.0, 6.5), (6.5, 10.0)]);
        assert_eq!(best_stretch(&json!({ "hasVideo": false }), 5.0), None);
    }
}
