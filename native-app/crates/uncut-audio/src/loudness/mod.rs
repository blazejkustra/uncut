//! How loud a mix is, and the gain that makes it as loud as asked for.

mod kept;
mod meter;
mod search;
mod trace;

use std::io;
use std::ops::RangeInclusive;
use std::sync::Arc;

use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_media::{Cancel, MediaError};
use uncut_model::Id;

pub use kept::KeptMix;
pub use meter::{Loudness, LoudnessMeter, MomentaryMeter};
pub use search::{LoudnessGain, find_loudness_gain};
pub use trace::LoudnessTrace;

use crate::{Block, MixEngine, OpenSound};

/// The mix before its loudness gain and limiter, as often as needed.
pub trait MixBlocks {
    fn rewind(&mut self);
    /// False at the end.
    fn next(&mut self, into: &mut Block) -> bool;
}

#[derive(Debug, thiserror::Error)]
pub enum LoudnessError {
    /// Of the temporary file.
    #[error("{0}")]
    File(#[from] io::Error),
    /// Without the sound of this media the loudness is another one.
    #[error("{1}")]
    Media(Id, MediaError),
    #[error("{0} LUFS is out of range [-70 - -5]")]
    Target(f64),
}

/// What ffmpeg's `loudnorm` takes.
const TARGETS: RangeInclusive<f64> = -70.0..=-5.0;

/// The gain that brings the first `length` samples of a project to a target. None for silence, and
/// when it is cancelled. The mix lies in a temporary file meanwhile.
pub fn loudness_gain(
    open: OpenSound,
    timeline: &Arc<Timeline>,
    measured: Arc<Measured>,
    length: u64,
    target_lufs: f64,
    cancel: &Cancel,
) -> Result<Option<LoudnessGain>, LoudnessError> {
    let mut mix = MixEngine::new(open);
    mix.set_timeline(Arc::clone(timeline), measured);
    if !mix.has_sound() {
        return Ok(None);
    }
    if !TARGETS.contains(&target_lufs) {
        return Err(LoudnessError::Target(target_lufs));
    }
    let mut kept = KeptMix::of(&mut mix, length, cancel)?;
    if let Some((media, error)) = mix.take_errors().into_iter().next() {
        return Err(LoudnessError::Media(media, error));
    }
    let gain = find_loudness_gain(timeline.project(), target_lufs, &mut kept, cancel);
    kept.into_result()?;
    Ok(gain)
}
