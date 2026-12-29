//! The offline voice. `Speaker` reads a text in a voice, and `VoiceMaker` makes a voice out of a
//! recording. Both work with the model files that `uncut-server` downloads.

mod error;
mod higgs;
mod place;
mod resample;
mod reverb;
mod sound;
mod speaker;
mod spoken;
#[cfg(any(test, feature = "test-support"))]
mod tiny;
mod voice;
mod weights;

pub use self::error::VoiceError;
pub use self::place::Place;
pub use self::sound::wav;
pub use self::speaker::{ModelFiles, Speaker, VoiceMaker};
#[cfg(any(test, feature = "test-support"))]
pub use self::tiny::{serve_tiny_model, write_tiny_model};
pub use self::voice::{FRAMES_PER_SECOND, SAMPLE_RATE, Voice};
