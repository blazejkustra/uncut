//! The tempo and the beats, from how much the sound rises.

use uncut_compat::number::round;

use super::params::{
    COMB, FRAME_RATE, HALF_PULSE, MAX_BPM, MIN_BPM, PRIOR_BPM, PRIOR_OCTAVES, TIGHTNESS,
};

/// How far the top of the curve through three values is from the middle one, from -0.5 to 0.5.
pub(super) fn vertex(before: f64, middle: f64, after: f64) -> f64 {
    let bend = before - 2.0 * middle + after;
    if bend < 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

fn vertex_at(values: &[f64], index: usize) -> f64 {
    index as f64 + vertex(values[index - 1], values[index], values[index + 1])
}

pub(super) fn quantile(values: &[f64], share: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let last = sorted.len().saturating_sub(1);
    let index = (share * last as f64).floor() as usize;
    sorted.get(index).copied().unwrap_or_default()
}

/// How alike the values are to themselves, up to `most` frames later.
fn autocorrelation(values: &[f64], most: usize) -> Vec<f64> {
    let at = |lag: usize| {
        let later = values.get(lag..).unwrap_or_default();
        later.iter().zip(values).map(|(a, b)| a * b).sum()
    };
    (0..=most).map(at).collect()
}

fn between(values: &[f64], index: f64) -> f64 {
    let whole = index.floor() as usize;
    match (values.get(whole), values.get(whole + 1)) {
        (Some(low), Some(high)) => low + (high - low) * (index - whole as f64),
        (Some(low), None) => *low,
        (None, _) => 0.0,
    }
}

pub(super) struct Tempo {
    /// Frames from one beat to the next.
    pub period: f64,
    /// How clear the pulse is, from 0 to 1.
    pub clarity: f64,
}

struct Peak {
    top: f64,
    lag: f64,
}

/// The highest value within two lags of `lag`.
fn peak_near(likeness: &[f64], lag: f64) -> Peak {
    let mut peak = Peak { top: 0.0, lag };
    let first = (lag.floor() - 2.0).max(1.0) as usize;
    let last = (likeness.len() - 2).min(lag.ceil() as usize + 2);
    for index in first..=last {
        let value = likeness[index];
        let is_top = value >= likeness[index - 1] && value >= likeness[index + 1];
        if value > peak.top && is_top {
            peak = Peak {
                top: value,
                lag: vertex_at(likeness, index),
            };
        }
    }
    peak
}

fn bpm_of_lag(lag: f64) -> f64 {
    60.0 * FRAME_RATE / lag
}

fn octaves_from_prior(lag: f64) -> f64 {
    (bpm_of_lag(lag) / PRIOR_BPM).log2()
}

/// How well a beat every `lag` frames fits. Multiples of the beat weigh less the further they are:
/// every second multiple of a fast beat is one of a beat half as fast, which would win when every
/// other beat is louder.
fn score(likeness: &[f64], lag: usize) -> f64 {
    let multiples = (1..=COMB).map(|k| {
        let value = between(likeness, (lag * k) as f64).max(0.0);
        value / k as f64
    });
    let octaves = octaves_from_prior(lag as f64) / PRIOR_OCTAVES;
    multiples.sum::<f64>() * (-0.5 * octaves * octaves).exp()
}

/// The beat of a sound and how clear it is.
pub(super) fn tempo_of(rises: &[f32]) -> Option<Tempo> {
    let count = rises.len().max(1) as f64;
    let mean = rises.iter().map(|rise| f64::from(*rise)).sum::<f64>() / count;
    let level: Vec<f64> = rises.iter().map(|rise| f64::from(*rise) - mean).collect();
    let first = (60.0 / MAX_BPM * FRAME_RATE).floor() as usize;
    let last = (60.0 / MIN_BPM * FRAME_RATE).ceil() as usize;
    let likeness = autocorrelation(&level, last * COMB + 1);
    if likeness[0] <= 0.0 {
        return None;
    }

    let scores: Vec<f64> = (0..=last + 1)
        .map(|lag| {
            if lag < first {
                0.0
            } else {
                score(&likeness, lag)
            }
        })
        .collect();
    let mut best = first;
    for lag in first..=last {
        if scores[lag] > scores[best] {
            best = lag;
        }
    }
    if scores[best] <= 0.0 {
        return None;
    }
    let mut period = if best > first && best < last {
        vertex_at(&scores, best)
    } else {
        best as f64
    };

    let half = peak_near(&likeness, period / 2.0);
    let is_nearer = octaves_from_prior(half.lag).abs() < octaves_from_prior(period).abs();
    let is_strong = half.top >= HALF_PULSE * peak_near(&likeness, period).top;
    if bpm_of_lag(half.lag) <= MAX_BPM && is_nearer && is_strong {
        period = half.lag;
    }
    let peak = peak_near(&likeness, period).top;
    let peak = peak.max(between(&likeness, period));
    Some(Tempo {
        period,
        clarity: (peak / likeness[0]).clamp(0.0, 1.0),
    })
}

/// The rises in units of their own deviation, smoothed over a small part of a beat.
fn smoothed(rises: &[f32], period: f64) -> Vec<f64> {
    let count = rises.len() as f64;
    let mean = rises.iter().map(|rise| f64::from(*rise)).sum::<f64>() / count;
    let squares = rises.iter().map(|rise| (f64::from(*rise) - mean).powi(2));
    let deviation = (squares.sum::<f64>() / count).sqrt();
    let deviation = if deviation == 0.0 { 1.0 } else { deviation };

    let sigma = (period / 32.0).max(0.5);
    let reach = (sigma * 3.0).ceil() as usize;
    let kernel: Vec<f64> = (0..=2 * reach)
        .map(|index| {
            let distance = (index as f64 - reach as f64) / sigma;
            (-0.5 * distance * distance).exp()
        })
        .collect();
    let whole: f64 = kernel.iter().sum();
    let at = |frame: usize| {
        let first = frame.saturating_sub(reach);
        let near = &rises[first..rises.len().min(frame + reach + 1)];
        let weights = &kernel[first + reach - frame..];
        let sum: f64 = near
            .iter()
            .zip(weights)
            .map(|(rise, weight)| f64::from(*rise) * weight)
            .sum();
        sum / whole / deviation
    };
    (0..rises.len()).map(at).collect()
}

/// The best way to each frame, beat by beat: what it's worth and the beat before.
struct Chain {
    worth: Vec<f64>,
    before: Vec<Option<usize>>,
}

fn chain_of(level: &[f64], period: f64) -> Chain {
    let shortest = round(period / 2.0) as usize;
    let longest = round(2.0 * period) as usize;
    let costs: Vec<f64> = (shortest..=longest)
        .map(|gap| -TIGHTNESS * (gap as f64 / period).ln().powi(2))
        .collect();
    let opening = &level[..level.len().min(longest * 4)];
    let audible = 0.01 * opening.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    let mut chain = Chain {
        worth: Vec::with_capacity(level.len()),
        before: Vec::with_capacity(level.len()),
    };
    let mut has_begun = false;
    for (frame, value) in level.iter().enumerate() {
        let mut best = f64::NEG_INFINITY;
        let mut before = None;
        for (gap, cost) in (shortest..=longest).zip(&costs) {
            let Some(earlier) = frame.checked_sub(gap) else {
                break;
            };
            let worth = chain.worth[earlier] + cost;
            if worth > best {
                best = worth;
                before = Some(earlier);
            }
        }
        let is_first = best <= 0.0 || (!has_begun && *value < audible);
        if is_first {
            before = None;
        }
        let gained = if before.is_some() { best } else { 0.0 };
        chain.worth.push(value + gained);
        chain.before.push(before);
        has_begun |= *value >= audible;
    }
    chain
}

/// The last frame that ends a chain worth something.
fn last_beat(worth: &[f64]) -> Option<usize> {
    let tops: Vec<usize> = (1..worth.len().saturating_sub(1))
        .filter(|i| worth[*i] > worth[i - 1] && worth[*i] >= worth[i + 1])
        .collect();
    let heights: Vec<f64> = tops.iter().map(|top| worth[*top]).collect();
    let median = quantile(&heights, 0.5);
    let is_high = |top: &&usize| worth[**top] >= 0.5 * median;
    tops.iter().rev().find(is_high).or(tops.last()).copied()
}

/// The frames of the beats, for a beat every `period` frames (Ellis 2007).
pub(super) fn track_beats(rises: &[f32], period: f64) -> Vec<f64> {
    if rises.is_empty() {
        return Vec::new();
    }
    let level = smoothed(rises, period);
    let chain = chain_of(&level, period);
    let Some(last) = last_beat(&chain.worth) else {
        return Vec::new();
    };
    let mut beats: Vec<usize> =
        std::iter::successors(Some(last), |beat| chain.before[*beat]).collect();
    beats.reverse();

    let squares: f64 = beats.iter().map(|beat| level[*beat].powi(2)).sum();
    let typical = (squares / beats.len() as f64).sqrt();
    let is_strong = |beat: &usize| level[*beat] >= 0.5 * typical;
    let first = beats.iter().position(is_strong).unwrap_or(beats.len());
    let end = beats
        .iter()
        .rposition(is_strong)
        .map_or(first, |last| last + 1);
    beats[first..end]
        .iter()
        .map(|&beat| {
            if beat > 0 && beat + 1 < level.len() {
                vertex_at(&level, beat)
            } else {
                beat as f64
            }
        })
        .collect()
}

/// The tempo of a line through the beats, which is much finer than one gap.
pub(super) fn bpm_of(beats: &[f64], otherwise: f64) -> f64 {
    if beats.len() < 4 {
        return otherwise;
    }
    let gaps: Vec<f64> = beats.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let median = quantile(&gaps, 0.5);
    if median <= 0.0 {
        return otherwise;
    }
    let mut numbers = vec![0.0];
    for gap in &gaps {
        let last = numbers[numbers.len() - 1];
        numbers.push(last + round(gap / median).max(1.0));
    }
    let count = beats.len() as f64;
    let mean_number = numbers.iter().sum::<f64>() / count;
    let mean_time = beats.iter().sum::<f64>() / count;
    let mut together = 0.0;
    let mut spread = 0.0;
    for (number, time) in numbers.iter().zip(beats) {
        together += (number - mean_number) * (time - mean_time);
        spread += (number - mean_number).powi(2);
    }
    let slope = if spread > 0.0 {
        together / spread
    } else {
        median
    };
    if slope > 0.0 { 60.0 / slope } else { otherwise }
}
