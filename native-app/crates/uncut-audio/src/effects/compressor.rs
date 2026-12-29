use uncut_core::sound::{Compressor as Settings, gain_of};

use crate::RATE;

/// Turns loud parts down. It follows the louder side, and both get the same gain.
#[derive(Clone, Debug)]
pub struct Compressor {
    numbers: Numbers,
    /// The level it has followed so far, 1 for full scale.
    level: f32,
}

#[derive(Clone, Copy, Debug)]
struct Numbers {
    threshold: f32,
    /// What a level over the threshold is raised to, to get its gain.
    slope: f32,
    /// The share of the way to a new level it goes in each sample.
    attack: f32,
    release: f32,
    makeup: f32,
}

/// A level is followed to 98 % within the time that is set: four times the time constant.
const TIME_CONSTANTS: f64 = 4.0;

impl Numbers {
    fn new(settings: &Settings) -> Self {
        let share = |ms: f64| {
            let samples = ms / 1000.0 * f64::from(RATE);
            (TIME_CONSTANTS / samples).min(1.0) as f32
        };
        Self {
            threshold: 10_f64.powf(settings.threshold_db / 20.0) as f32,
            slope: (1.0 / settings.ratio - 1.0) as f32,
            attack: share(settings.attack_ms),
            release: share(settings.release_ms),
            makeup: gain_of(settings.makeup_db) as f32,
        }
    }
}

impl Compressor {
    pub fn new(settings: &Settings) -> Self {
        Self {
            numbers: Numbers::new(settings),
            level: 0.0,
        }
    }

    pub fn set(&mut self, settings: &Settings) {
        self.numbers = Numbers::new(settings);
    }

    /// Returns the lowest gain it gave, without the make-up.
    pub fn process(&mut self, sound: &mut [[f32; 2]]) -> f32 {
        let numbers = self.numbers;
        let mut lowest = 1.0_f32;
        for sample in sound {
            let loudest = sample[0].abs().max(sample[1].abs());
            let share = if loudest > self.level {
                numbers.attack
            } else {
                numbers.release
            };
            self.level += (loudest - self.level) * share;
            let mut gain = 1.0;
            if self.level > numbers.threshold {
                gain = (self.level / numbers.threshold).powf(numbers.slope);
                lowest = lowest.min(gain);
            }
            *sample = sample.map(|side| side * gain * numbers.makeup);
        }
        lowest
    }
}
