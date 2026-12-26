//! How loud a mix is, and the gain that makes it as loud as asked for.

mod kept;
mod meter;
mod search;

use std::io;
use std::sync::Arc;

use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_media::Cancel;

pub use kept::KeptMix;
pub use meter::{Loudness, LoudnessMeter, MomentaryMeter};
pub use search::{LoudnessGain, find_loudness_gain};

use crate::{Block, MixEngine, OpenSound};

/// The mix before its loudness gain and limiter, as often as needed.
pub trait MixBlocks {
    fn rewind(&mut self);
    /// False at the end.
    fn next(&mut self, into: &mut Block) -> bool;
}

/// The gain that brings the first `length` samples of a project to a target. None for silence, and
/// when it is cancelled. The mix lies in a temporary file meanwhile.
pub fn loudness_gain(
    open: OpenSound,
    timeline: &Arc<Timeline>,
    measured: Arc<Measured>,
    length: u64,
    target_lufs: f64,
    cancel: &Cancel,
) -> io::Result<Option<LoudnessGain>> {
    let mut mix = MixEngine::new(open);
    mix.set_timeline(Arc::clone(timeline), measured);
    if !mix.has_sound() {
        return Ok(None);
    }
    let mut kept = KeptMix::of(&mut mix, length, cancel)?;
    let gain = find_loudness_gain(timeline.project(), target_lufs, &mut kept, cancel);
    kept.into_result()?;
    Ok(gain)
}
