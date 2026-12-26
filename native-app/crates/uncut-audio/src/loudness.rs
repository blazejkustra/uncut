use crate::Block;

/// The mix before its loudness gain and limiter, as often as needed.
pub trait MixBlocks {
    fn rewind(&mut self);
    /// False at the end.
    fn next(&mut self, into: &mut Block) -> bool;
}

/// The gain that brings a mix to a target, and the loudness measured with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudnessGain {
    pub gain_db: f64,
    pub lufs: f64,
}
