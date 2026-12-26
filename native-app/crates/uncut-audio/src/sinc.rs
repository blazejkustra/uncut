//! Sound between the samples: a windowed sinc, asked for any moment without a memory of the last
//! one, so a mix is the same wherever it was started.

use std::f64::consts::PI;

/// Zero crossings on each side of the middle.
const CROSSINGS: usize = 16;
const PHASES: usize = 256;
/// Of the lower of the two rates' halves.
const CUTOFF: f64 = 0.97;
/// The Kaiser window's shape: 90 dB of attenuation.
const BETA: f64 = 9.0;

/// Reads a sound faster or slower than it was recorded.
#[derive(Debug)]
pub struct Sinc {
    /// Samples on each side of a moment that sound in it.
    reach: usize,
    /// `2 * reach` weights for each phase, and one phase more to blend the last one with.
    weights: Vec<f32>,
}

impl Sinc {
    /// `step`: samples read for each sample given.
    pub fn new(step: f64) -> Self {
        let reach = Self::reach_of(step);
        let cutoff = CUTOFF / step.max(1.0);
        let phases = (0..=PHASES).flat_map(|phase| {
            let after = phase as f64 / PHASES as f64;
            let own: Vec<f64> = (0..2 * reach)
                .map(|tap| tap as f64 - (reach - 1) as f64 - after)
                .map(|away| sinc(away * cutoff) * kaiser(away / reach as f64))
                .collect();
            let sum: f64 = own.iter().sum();
            own.into_iter().map(move |weight| (weight / sum) as f32)
        });
        Self {
            reach,
            weights: phases.collect(),
        }
    }

    pub fn reach_of(step: f64) -> usize {
        (CROSSINGS as f64 * step.max(1.0)).ceil() as usize
    }

    pub fn reach(&self) -> usize {
        self.reach
    }

    /// `around` holds the samples `reach() - 1` before the moment's whole sample up to `reach()`
    /// after it. `after` is what the moment has beyond that sample, 0 to 1.
    pub fn at(&self, around: &[[f32; 2]], after: f64) -> [f32; 2] {
        let taps = 2 * self.reach;
        let place = after * PHASES as f64;
        let phase = (place as usize).min(PHASES - 1);
        let blend = (place - phase as f64) as f32;
        let (this, next) = self.weights[phase * taps..][..2 * taps].split_at(taps);
        let mut sum = [0.0; 2];
        for ((sample, this), next) in around[..taps].iter().zip(this).zip(next) {
            let weight = this + (next - this) * blend;
            sum[0] += sample[0] * weight;
            sum[1] += sample[1] * weight;
        }
        sum
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// From the middle, 0, to an end, 1.
fn kaiser(x: f64) -> f64 {
    bessel(BETA * (1.0 - x * x).max(0.0).sqrt()) / bessel(BETA)
}

/// The modified Bessel function of the first kind and order 0.
fn bessel(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for n in 1..50 {
        term *= (x / (2.0 * f64::from(n))).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f64, rate: f64, at: f64) -> f64 {
        (2.0 * PI * hertz * at / rate).sin()
    }

    fn largest_error(step: f64, hertz: f64) -> f64 {
        let rate = 48_000.0;
        let sinc = Sinc::new(step);
        let sound: Vec<[f32; 2]> = (0..40_000)
            .map(|at| [tone(hertz, rate, f64::from(at)) as f32; 2])
            .collect();
        let errors = (0..500).map(|k| {
            let moment = 2000.3 + f64::from(k) * step;
            let whole = moment.floor() as usize;
            let around = &sound[whole + 1 - sinc.reach()..];
            let [left, _] = sinc.at(around, moment.fract());
            (f64::from(left) - tone(hertz, rate, moment)).abs()
        });
        errors.fold(0.0, f64::max)
    }

    #[test]
    fn a_tone_stays_the_tone_at_any_speed() {
        for (step, hertz) in [
            (0.91875, 15_000.0),
            (0.8, 440.0),
            (1.5, 9_000.0),
            (10.0, 900.0),
        ] {
            let error = largest_error(step, hertz);
            assert!(error < 1e-3, "{step}: {error}");
        }
    }

    #[test]
    fn what_would_fold_back_is_gone() {
        let sinc = Sinc::new(2.0);
        let sound: Vec<[f32; 2]> = (0..4000)
            .map(|at| [tone(18_000.0, 48_000.0, f64::from(at)) as f32; 2])
            .collect();
        let heard = (0..500).map(|k| {
            let [left, _] = sinc.at(&sound[1000 + 2 * k..], 0.0);
            left.abs()
        });
        assert!(heard.fold(0.0, f32::max) < 1e-3);
    }
}
