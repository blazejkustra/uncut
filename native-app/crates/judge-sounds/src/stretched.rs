use std::f64::consts::TAU;
use std::fmt;
use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};

const RATE: usize = 48_000;
/// Sounds are compared second by second, each half over the last one.
const WINDOW: usize = RATE;
const STEP: usize = WINDOW / 2;
/// The end counts for less: atempo gets no sound from beyond the end of a clip.
const END: usize = RATE / 2;
/// Quieter seconds have nothing to compare.
const SILENCE_DB: f64 = -50.0;

/// The envelope has a value every millisecond, over 10 ms.
const MILLISECOND: usize = RATE / 1000;
const ENVELOPE_HALF: usize = 5 * MILLISECOND;
const FARTHEST_MS: isize = 80;
/// Envelopes that differ by less than this share of their power show no lag.
const SAME_ENVELOPE: f64 = 0.01;

const SPECTRUM: usize = 1 << 16;
const LOWEST_HZ: f64 = 100.0;
const CENTS_STEP: f64 = 5.0;
/// Six octaves.
const CENTS_COUNT: usize = 1440;
const FARTHEST_CENTS_STEPS: isize = 40;
/// Thirds of an octave from 100 Hz to 10 kHz. Quieter ones than this under the loudest are left out.
const BANDS: usize = 21;
const HEARD_BAND_DB: f64 = 15.0;
/// Another place has to be this much better than none.
const CLEARLY_BETTER: f64 = 0.95;

/// How close a sound at another speed comes to another one. Two ways to keep the pitch take their
/// pieces from different places, so samples can't be compared: what is heard is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Likeness {
    /// The largest difference of a second's level, in dB.
    pub level_db: f64,
    /// How much later the sound comes: in the middle of all seconds, and in the worst.
    pub lag_ms: f64,
    pub worst_lag_ms: f64,
    /// How much higher the worst second is.
    pub pitch_cents: f64,
    /// The largest difference of a third of an octave, in dB.
    pub band_db: f64,
    pub longer: isize,
}

impl fmt::Display for Likeness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:>6.3} dB, {:.0} ms, at worst {:.0} ms, {:.0} cents, bands {:.1} dB",
            self.level_db, self.lag_ms, self.worst_lag_ms, self.pitch_cents, self.band_db
        )
    }
}

pub fn compare(expected: &[[f32; 2]], mixed: &[[f32; 2]]) -> Likeness {
    let analyser = Analyser::new();
    let end = expected.len().min(mixed.len()).saturating_sub(END);
    let mut likeness = Likeness {
        longer: mixed.len() as isize - expected.len() as isize,
        ..Likeness::default()
    };
    let mut lags = Vec::new();
    for side in 0..2 {
        let expected: Vec<f64> = expected.iter().map(|it| f64::from(it[side])).collect();
        let mixed: Vec<f64> = mixed.iter().map(|it| f64::from(it[side])).collect();
        let envelopes = [envelope(&expected), envelope(&mixed)];
        for start in (0..=end.saturating_sub(WINDOW)).step_by(STEP) {
            let second = [&expected, &mixed].map(|sound| &sound[start..start + WINDOW]);
            let [level, own_level] = second.map(level_db);
            if level < SILENCE_DB {
                continue;
            }
            likeness.level_db = largest(likeness.level_db, own_level - level);
            lags.push(lag(&envelopes, start / MILLISECOND));
            let [spectrum, own] = second.map(|sound| analyser.spectrum(sound));
            likeness.pitch_cents = largest(likeness.pitch_cents, pitch(&spectrum, &own));
            likeness.band_db = largest(likeness.band_db, band_difference(&spectrum, &own));
        }
    }
    lags.sort_by(f64::total_cmp);
    likeness.lag_ms = lags.get(lags.len() / 2).copied().unwrap_or(0.0);
    likeness.worst_lag_ms = lags.iter().copied().fold(0.0, largest);
    likeness
}

/// Whichever is further from none.
fn largest(a: f64, b: f64) -> f64 {
    if b.abs() > a.abs() { b } else { a }
}

fn decibels(power: f64) -> f64 {
    10.0 * (power + 1e-20).log10()
}

fn level_db(sound: &[f64]) -> f64 {
    decibels(sound.iter().map(|sample| sample * sample).sum::<f64>() / sound.len() as f64)
}

fn envelope(sound: &[f64]) -> Vec<f64> {
    let mut power = vec![0.0; sound.len() + 1];
    for (at, sample) in sound.iter().enumerate() {
        power[at + 1] = power[at] + sample * sample;
    }
    let middles = (0..sound.len()).step_by(MILLISECOND);
    let level = |middle: usize| {
        let end = (middle + ENVELOPE_HALF).min(sound.len());
        let start = middle.saturating_sub(ENVELOPE_HALF);
        ((power[end] - power[start]).max(0.0) / (2 * ENVELOPE_HALF) as f64).sqrt()
    };
    middles.map(level).collect()
}

fn lag([expected, own]: &[Vec<f64>; 2], from: usize) -> f64 {
    let second = &expected[from..(from + 1000).min(expected.len())];
    let power: f64 = second.iter().map(|it| it * it).sum();
    if difference(second, own, from as isize) < SAME_ENVELOPE * power {
        return 0.0;
    }
    best_place(FARTHEST_MS, |moved| {
        difference(second, own, from as isize + moved)
    }) as f64
}

fn pitch(expected: &[f64], own: &[f64]) -> f64 {
    let edge = FARTHEST_CENTS_STEPS;
    let [expected, own] = [expected, own].map(by_cents);
    let middle = &expected[edge as usize..CENTS_COUNT - edge as usize];
    CENTS_STEP * best_place(edge, |moved| difference(middle, &own, edge + moved)) as f64
}

/// The difference of `a` and what lies in `b` from a place on. Beyond its ends, that is nothing.
fn difference(a: &[f64], b: &[f64], from: isize) -> f64 {
    let there = |k: usize| {
        let place = from.checked_add_unsigned(k)?;
        b.get(usize::try_from(place).ok()?)
    };
    let pairs = a.iter().enumerate();
    pairs
        .map(|(k, a)| (a - there(k).unwrap_or(&0.0)).powi(2))
        .sum()
}

/// Where the difference is smallest. Of places that are about as good, the one nearest to none.
fn best_place(farthest: isize, difference: impl Fn(isize) -> f64) -> isize {
    let mut best = (0, difference(0));
    for away in 1..=farthest {
        for place in [away, -away] {
            let difference = difference(place);
            if difference < CLEARLY_BETTER * best.1 || (best.0 != 0 && difference < best.1) {
                best = (place, difference);
            }
        }
    }
    best.0
}

struct Analyser(Arc<dyn RealToComplex<f64>>);

impl Analyser {
    fn new() -> Self {
        Self(RealFftPlanner::new().plan_fft_forward(SPECTRUM))
    }

    /// The power of each frequency.
    fn spectrum(&self, sound: &[f64]) -> Vec<f64> {
        let mut input = self.0.make_input_vec();
        for (k, (place, sample)) in input.iter_mut().zip(sound).enumerate() {
            let turn = TAU * k as f64 / sound.len() as f64;
            *place = sample * (0.5 - 0.5 * turn.cos());
        }
        let mut output = self.0.make_output_vec();
        self.0
            .process(&mut input, &mut output)
            .expect("buffers of the plan's lengths");
        output.iter().map(|bin| bin.norm_sqr()).collect()
    }
}

fn bin_of(hertz: f64) -> f64 {
    hertz * SPECTRUM as f64 / RATE as f64
}

/// The loudest amplitude in every step of so many cents.
fn by_cents(spectrum: &[f64]) -> Vec<f64> {
    let edge = |step: usize| bin_of(LOWEST_HZ * (step as f64 * CENTS_STEP / 1200.0).exp2());
    (0..CENTS_COUNT)
        .map(|step| {
            let first = edge(step).round() as usize;
            let end = (edge(step + 1).round() as usize).max(first + 1);
            let power = spectrum[first..end].iter().copied().fold(0.0, f64::max);
            power.sqrt()
        })
        .collect()
}

fn band_difference(expected: &[f64], own: &[f64]) -> f64 {
    let [expected, own] = [expected, own].map(|spectrum| {
        let edge = |half: f64| bin_of(LOWEST_HZ * (half / 3.0).exp2()) as usize;
        let band = |band: usize| &spectrum[edge(band as f64 - 0.5)..edge(band as f64 + 0.5)];
        (0..BANDS)
            .map(|at| decibels(band(at).iter().sum()))
            .collect::<Vec<_>>()
    });
    let loudest = expected.iter().copied().fold(f64::MIN, f64::max);
    let pairs = expected.iter().zip(&own);
    let heard = pairs.filter(|(expected, _)| **expected > loudest - HEARD_BAND_DB);
    heard
        .map(|(expected, own)| own - expected)
        .fold(0.0, largest)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three harmonics that come and go four times a second.
    fn voice(speed: f64, pitch: f64) -> Vec<[f32; 2]> {
        let sample = |k: usize| {
            let seconds = k as f64 / RATE as f64;
            let loud = (TAU * 2.0 * seconds * speed).sin().max(0.0);
            let harmonics = [1.0, 2.0, 5.0].map(|n| (TAU * 200.0 * n * pitch * seconds).sin() / n);
            (0.2 * loud * harmonics.iter().sum::<f64>()) as f32
        };
        (0..4 * RATE).map(|k| [sample(k); 2]).collect()
    }

    #[test]
    fn the_same_sound_has_no_difference() {
        let sound = voice(1.0, 1.0);
        assert_eq!(compare(&sound, &sound), Likeness::default());
    }

    #[test]
    fn hears_pitch_and_time_apart() {
        let sound = voice(1.0, 1.0);
        let higher = compare(&sound, &voice(1.0, 1.0116));
        assert!((higher.pitch_cents - 20.0).abs() <= 5.0, "{higher}");
        assert!(higher.worst_lag_ms.abs() <= 1.0, "{higher}");
        let mut late = vec![[0.0; 2]; 12 * MILLISECOND];
        late.extend(&sound[..sound.len() - 12 * MILLISECOND]);
        let late = compare(&sound, &late);
        assert!((late.lag_ms - 12.0).abs() <= 1.0, "{late}");
        assert!(late.pitch_cents.abs() <= 5.0, "{late}");
        let faster = compare(&sound, &voice(1.02, 1.0));
        assert!(faster.worst_lag_ms.abs() > 30.0, "{faster}");
    }
}
