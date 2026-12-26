use uncut_model::Project;

use crate::Block;

/// Loudness gain, limiter and meter, after the mixer.
#[derive(Debug)]
pub struct MasterChain {}

impl MasterChain {
    pub fn new(_project: &Project) -> Self {
        Self {}
    }

    /// Takes effect within one block, without a click.
    pub fn set_loudness_gain(&mut self, _db: f64) {}

    /// Works in place. The output is `delay()` samples behind the input.
    pub fn process(&mut self, _block: &mut Block) {}

    pub fn delay(&self) -> usize {
        0
    }

    pub fn meters(&self) -> Meters {
        Meters::default()
    }

    pub fn reset(&mut self) {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meters {
    pub peak: [f32; 2],
    pub reduction_db: f32,
    pub momentary_lufs: Option<f32>,
}
