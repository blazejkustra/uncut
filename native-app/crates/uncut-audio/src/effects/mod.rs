//! What the effects of a track do to its sound, one after another in the order of their list.

mod compressor;
mod denoise;
mod filter;

use uncut_core::sound::Stage;

use crate::RATE;
use compressor::Compressor;
use denoise::{Denoiser, HOP};
use filter::Filter;

/// What a filter remembers is gone after this long, in milliseconds.
const SHORT_MEMORY: f64 = 200.0;
/// What a sound covered 50 dB down is gone from the noise removal after this long.
const DENOISER_MEMORY: f64 = 600.0;
/// A compressor has forgotten 99.97 % of a level after so many times its attack or release.
const COMPRESSOR_MEMORY: f64 = 2.0;

#[derive(Clone, Debug, Default)]
pub struct Chain {
    steps: Vec<Step>,
    /// How far the compressors went down in the sound processed last, 0 dB or less.
    reduction_db: f32,
}

#[derive(Clone, Debug)]
enum Step {
    Filter(Filter),
    Compressor(Compressor),
    Denoise(Box<Denoiser>),
}

impl Step {
    fn new(stage: &Stage) -> Self {
        match stage {
            Stage::Filter(settings) => Self::Filter(Filter::new(settings)),
            Stage::Compressor(settings) => Self::Compressor(Compressor::new(settings)),
            Stage::Denoise(settings) => Self::Denoise(Box::new(Denoiser::new(settings))),
        }
    }

    /// False for a stage of another kind.
    fn set(&mut self, stage: &Stage) -> bool {
        match (self, stage) {
            (Self::Filter(filter), Stage::Filter(settings)) => filter.set(settings),
            (Self::Compressor(compressor), Stage::Compressor(settings)) => compressor.set(settings),
            (Self::Denoise(denoiser), Stage::Denoise(settings)) => denoiser.set(settings),
            _ => return false,
        }
        true
    }
}

impl Chain {
    /// Chains have to begin at a multiple of this many samples, so that the same sound is cut into
    /// the same pieces wherever they begin.
    pub const GRID: u64 = HOP as u64;

    pub fn new(stages: &[Stage]) -> Self {
        Self {
            steps: stages.iter().map(Step::new).collect(),
            reduction_db: 0.0,
        }
    }

    /// Takes over other settings and goes on from what it remembers. False when the stages are of
    /// other kinds.
    pub fn set(&mut self, stages: &[Stage]) -> bool {
        let is_as_long = self.steps.len() == stages.len();
        let mut pairs = self.steps.iter_mut().zip(stages);
        is_as_long && pairs.all(|(step, stage)| step.set(stage))
    }

    /// Changes the sound in place. It comes out `delay_of` samples late, and not always as much of
    /// it as went in.
    pub fn process(&mut self, sound: &mut Vec<[f32; 2]>) {
        let mut gain = 1.0;
        for step in &mut self.steps {
            match step {
                Step::Filter(filter) => filter.process(sound),
                Step::Compressor(compressor) => gain *= compressor.process(sound),
                Step::Denoise(denoiser) => denoiser.process(sound),
            }
        }
        self.reduction_db = 20.0 * gain.log10();
    }

    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    pub fn delay_of(stages: &[Stage]) -> usize {
        let delays = stages.iter().map(|stage| match stage {
            Stage::Denoise(_) => Denoiser::DELAY,
            _ => 0,
        });
        delays.sum()
    }

    /// How long a chain has to run before it sounds as if it had always run, in samples.
    pub fn memory_of(stages: &[Stage]) -> u64 {
        let memories = stages.iter().map(|stage| match stage {
            Stage::Compressor(settings) => {
                COMPRESSOR_MEMORY * settings.attack_ms.max(settings.release_ms)
            }
            Stage::Denoise(_) => DENOISER_MEMORY,
            Stage::Filter(_) => SHORT_MEMORY,
        });
        let longest = memories.fold(SHORT_MEMORY, f64::max);
        (longest / 1000.0 * f64::from(RATE)) as u64 + Self::delay_of(stages) as u64
    }
}
