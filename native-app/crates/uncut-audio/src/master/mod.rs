use uncut_core::sound::{gain_of, limiter_ceiling_db};
use uncut_model::Project;

mod limiter;
mod peaks;

use crate::{Block, Level, Meters};
use limiter::Limiter;

/// The limiter works this far under its ceiling, because an encoder adds to the peaks.
pub const LIMITER_MARGIN_DB: f64 = 1.0;

/// Loudness gain, limiter and meter, after the mixer.
#[derive(Debug)]
pub struct MasterChain {
    limiter: Option<Limiter>,
    gain: f32,
    wanted_gain: f32,
    meters: Meters,
}

impl MasterChain {
    pub fn new(project: &Project) -> Self {
        let ceiling = limiter_ceiling_db(project);
        Self {
            limiter: ceiling
                .map(|ceiling| Limiter::new(gain_of(ceiling - LIMITER_MARGIN_DB) as f32)),
            gain: 1.0,
            wanted_gain: 1.0,
            meters: Meters::default(),
        }
    }

    /// Takes effect within one block, without a click.
    pub fn set_loudness_gain(&mut self, db: f64) {
        self.wanted_gain = gain_of(db) as f32;
    }

    /// Works in place. The output is `delay()` samples behind the input.
    pub fn process(&mut self, block: &mut Block) {
        let step = (self.wanted_gain - self.gain) / block.len() as f32;
        let mut lowest = 1.0_f32;
        for (k, sample) in block.iter_mut().enumerate() {
            let gain = self.gain + step * (k + 1) as f32;
            *sample = sample.map(|side| side * gain);
            if let Some(limiter) = &mut self.limiter {
                let reduction;
                (*sample, reduction) = limiter.next(*sample);
                lowest = lowest.min(reduction);
            }
        }
        self.gain = self.wanted_gain;
        self.meters = Level::of(block).into();
        self.meters.reduction_db = 20.0 * lowest.log10();
    }

    pub fn delay(&self) -> usize {
        self.limiter.as_ref().map_or(0, |_| Limiter::DELAY)
    }

    /// Of the last block. Nothing here measures the loudness.
    pub fn meters(&self) -> Meters {
        self.meters
    }

    pub fn reset(&mut self) {
        if let Some(limiter) = &mut self.limiter {
            limiter.reset();
        }
        self.gain = self.wanted_gain;
        self.meters = Meters::default();
    }
}
