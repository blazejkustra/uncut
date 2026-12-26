//! Media files, the same on every platform: what they are, where their frames lie, and their
//! frames, sounds, posters and waveforms through ffmpeg. Decoders of a platform plug in through
//! `FrameReader`.

mod bytes;
pub mod colour;
mod error;
mod frame;
pub mod index;
mod isobmff;
pub mod probe;
mod time;
pub mod tools;

pub use bytes::{ByteSource, FileBytes};
pub use colour::Colour;
pub use error::MediaError;
pub use frame::{Frame, PixelLayout, Pixels, Plane, PlaneShape, Rotation};
pub use time::MediaTime;
pub use uncut_model::MediaKind;
