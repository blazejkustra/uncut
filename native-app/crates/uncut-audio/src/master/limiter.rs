use std::collections::VecDeque;

use super::peaks::Peaks;

/// How long before a peak the gain starts to fall, in samples: 5 ms.
const ATTACK: usize = 240;
/// How long it takes from silence back to full level, in samples: 50 ms.
const RELEASE: f64 = 2400.0;

/// Holds peaks, those between the samples too, under a limit. The gain moves on straight lines:
/// down so that it's there when the peak is, then back up.
#[derive(Debug)]
pub struct Limiter {
    limit: f32,
    peaks: Peaks,
    /// The samples whose peaks are known and that aren't played yet.
    waiting: VecDeque<[f32; 2]>,
    /// The highest gain each of them may have.
    allowed: VecDeque<f64>,
    gain: f64,
    slope: f64,
    /// How many samples ahead the line ends, at a sample whose allowed gain it meets.
    meets: Option<usize>,
}

impl Limiter {
    pub const DELAY: usize = ATTACK + Peaks::DELAY;

    pub fn new(limit: f32) -> Self {
        let mut limiter = Self {
            limit,
            peaks: Peaks::default(),
            waiting: VecDeque::with_capacity(ATTACK + 1),
            allowed: VecDeque::with_capacity(ATTACK + 1),
            gain: 1.0,
            slope: 0.0,
            meets: None,
        };
        limiter.reset();
        limiter
    }

    pub fn reset(&mut self) {
        self.peaks = Peaks::default();
        self.waiting.clear();
        self.waiting.resize(ATTACK, [0.0; 2]);
        self.allowed.clear();
        self.allowed.resize(ATTACK, 1.0);
        self.gain = 1.0;
        self.slope = 0.0;
        self.meets = None;
    }

    /// Gives the sample from `DELAY` samples ago, and the gain it got.
    pub fn next(&mut self, sample: [f32; 2]) -> ([f32; 2], f32) {
        let (sample, peak) = self.peaks.next(sample);
        self.waiting.push_back(sample);
        self.allowed
            .push_back(f64::from((self.limit / peak).min(1.0)));
        self.bend_for_newest();
        let gain = self.gain as f32;
        let sample = self.waiting.pop_front().unwrap_or_default();
        self.allowed.pop_front();
        self.step();
        (sample.map(|side| side * gain), gain)
    }

    /// The newest sample is `ATTACK` samples ahead. A line that would pass over it goes down to it.
    fn bend_for_newest(&mut self) {
        let allowed = self.allowed[ATTACK];
        let reached = (self.gain + self.slope * ATTACK as f64).min(1.0);
        if allowed < reached {
            self.slope = (allowed - self.gain) / ATTACK as f64;
            self.meets = Some(ATTACK);
        }
    }

    fn step(&mut self) {
        self.gain += self.slope;
        self.meets = self.meets.map(|ahead| ahead - 1);
        if self.meets == Some(0) {
            self.turn();
        } else if self.gain >= 1.0 {
            self.gain = 1.0;
            self.slope = self.slope.min(0.0);
        }
    }

    /// At a peak: back up at the speed of the release, or slower when a later peak needs it.
    fn turn(&mut self) {
        self.gain = self.allowed[0];
        self.slope = (1.0 - self.gain) / RELEASE;
        self.meets = None;
        for (ahead, allowed) in self.allowed.iter().enumerate().skip(1) {
            let slope = (allowed - self.gain) / ahead as f64;
            if slope < self.slope {
                self.slope = slope;
                self.meets = Some(ahead);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: f32 = 0.5;

    fn limited(sound: impl Iterator<Item = f32>) -> Vec<(f32, f32)> {
        let mut limiter = Limiter::new(LIMIT);
        sound
            .map(|side| {
                let (sample, gain) = limiter.next([side, -side]);
                (sample[0], gain)
            })
            .collect()
    }

    fn tone(k: usize) -> f32 {
        (k as f32 * 0.05).sin()
    }

    #[test]
    fn leaves_quiet_sound_as_it_is() {
        let quiet = |k: usize| tone(k) * 0.49;
        let sound = limited((0..4800).map(quiet));
        for (k, (sample, gain)) in sound.iter().enumerate().skip(Limiter::DELAY) {
            assert_eq!((*sample, *gain), (quiet(k - Limiter::DELAY), 1.0), "{k}");
        }
    }

    #[test]
    fn no_burst_gets_over_the_limit() {
        let loudness = |k: usize| [0.2, 3.0, 0.4, 0.9, 1.5, 0.1][k / 137 % 6];
        let sound = limited((0..48_000).map(|k| tone(k) * loudness(k)));
        let loudest = sound.iter().map(|(sample, _)| sample.abs());
        let loudest = loudest.fold(0.0, f32::max);
        assert!(loudest <= LIMIT + 1e-6, "{loudest}");
    }

    #[test]
    fn goes_down_before_a_peak_and_back_up_after_it() {
        let peak = 1000;
        let sound = limited((0..6000).map(|k| if k == peak { 1.0 } else { 0.0 }));
        let gain = |k: usize| sound[k + Limiter::DELAY].1;
        assert_eq!(gain(peak - 300), 1.0);
        assert!(
            (0.7..0.8).contains(&gain(peak - 120)),
            "{}",
            gain(peak - 120)
        );
        assert!((gain(peak) - 0.5).abs() < 0.01);
        assert!((0.7..0.8).contains(&gain(peak + 1200)));
        assert_eq!(gain(peak + 2500), 1.0);
    }

    #[test]
    fn hears_peaks_between_the_samples() {
        let quarter =
            |k: usize| (std::f32::consts::FRAC_PI_4 + k as f32 * std::f32::consts::FRAC_PI_2).sin();
        let sound = limited((0..4800).map(|k| quarter(k) * 0.6));
        let (_, gain) = sound[4000];
        assert!((gain - LIMIT / 0.6).abs() < 0.02, "{gain}");
    }
}
