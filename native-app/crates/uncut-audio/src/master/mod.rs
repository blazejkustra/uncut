use uncut_core::sound::gain_of;
use uncut_model::{ModuleUse, Project};

mod limiter;
mod peaks;

use crate::Block;
use limiter::Limiter;

const LIMITER: &str = "audio.limiter";
const DEFAULT_CEILING_DB: f64 = -1.0;
const LOWEST_CEILING_DB: f64 = -12.0;
/// The limiter works this far under its ceiling, because an encoder adds to the peaks.
const MARGIN_DB: f64 = 1.0;

/// Loudness gain, limiter and meter, after the mixer.
#[derive(Debug)]
pub struct MasterChain {
    limiter: Option<Limiter>,
    gain: f32,
    wanted_gain: f32,
    meters: Meters,
}

/// Of the last block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meters {
    pub peak: [f32; 2],
    /// How far the limiter went down, 0 or less.
    pub reduction_db: f32,
    /// `None` until something measures it.
    pub momentary_lufs: Option<f32>,
}

impl MasterChain {
    pub fn new(project: &Project) -> Self {
        let ceiling = limiter_ceiling(project);
        Self {
            limiter: ceiling.map(|ceiling| Limiter::new(gain_of(ceiling - MARGIN_DB) as f32)),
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
        let mut peak = [0.0_f32; 2];
        for (k, sample) in block.iter_mut().enumerate() {
            let gain = self.gain + step * (k + 1) as f32;
            *sample = sample.map(|side| side * gain);
            if let Some(limiter) = &mut self.limiter {
                let reduction;
                (*sample, reduction) = limiter.next(*sample);
                lowest = lowest.min(reduction);
            }
            for (peak, side) in peak.iter_mut().zip(sample) {
                *peak = peak.max(side.abs());
            }
        }
        self.gain = self.wanted_gain;
        self.meters = Meters {
            peak,
            reduction_db: 20.0 * lowest.log10(),
            momentary_lufs: None,
        };
    }

    pub fn delay(&self) -> usize {
        self.limiter.as_ref().map_or(0, |_| Limiter::DELAY)
    }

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

/// None when it is bypassed. A project that doesn't name a limiter has one.
fn limiter_ceiling(project: &Project) -> Option<f64> {
    let master = project.master.as_ref();
    let effects = master.and_then(|master| master.effects.as_deref());
    let mut effects = effects.unwrap_or_default().iter();
    let own = effects.find(|effect| effect.module == LIMITER);
    own.map_or(Some(DEFAULT_CEILING_DB), ceiling_of)
}

fn ceiling_of(limiter: &ModuleUse) -> Option<f64> {
    let ceiling = limiter
        .params
        .as_ref()
        .and_then(|params| params.get("ceilingDb")?.as_f64())
        .unwrap_or(DEFAULT_CEILING_DB);
    (limiter.bypass != Some(true)).then(|| ceiling.clamp(LOWEST_CEILING_DB, 0.0))
}
