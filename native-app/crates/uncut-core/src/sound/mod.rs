//! What a project sounds like at a frame: which items are heard, how loud, and what ducks. The mix
//! itself, with its effects and limiter, is `uncut-audio`.

mod ducking;
mod envelope;
mod level;
mod mixer;
mod timeline;
mod volume;

pub use ducking::{DuckCurve, DuckKey, DuckSettings, duck_curves, duck_media};
pub use envelope::Envelope;
pub use level::{gain_of, master_gain, pan_gains, track_pan};
pub use mixer::{mix_note, tracks_on};
pub use timeline::Audible;

pub(crate) use level::GainCurve;
pub(crate) use mixer::sound_media;
pub(crate) use timeline::Sounds;
