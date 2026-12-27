//! Media files, the same on every platform: what they are, where their frames lie, and their
//! frames, sounds, posters and waveforms through ffmpeg. Decoders of a platform plug in through
//! `FrameReader`.

mod bytes;
mod cache;
mod cancel;
pub mod capture;
mod chain;
pub mod colour;
mod copies;
mod encode;
mod error;
mod file;
mod filmstrip;
mod frame;
pub mod index;
mod isobmff;
mod lane;
mod matte;
mod pipe;
mod pool;
mod poster;
pub mod probe;
mod rate;
pub mod remote;
mod sound;
mod source;
#[cfg(feature = "test-support")]
pub mod test_support;
mod time;
pub mod tools;
mod waveform;

pub use bytes::{ByteSource, FileBytes};
pub use cache::file_key;
pub use cancel::Cancel;
pub use chain::first_able;
pub use colour::Colour;
pub use copies::{
    BackwardsCopy, BackwardsSource, CopyFile, CopyFileState, Drawer, Makers, SMALL_COPY_BITS,
    SmallCopy, Weight, copies_in, copy_time_limit, find_backwards_copy, make_backwards_copy,
    make_small_copy, small_copy_scale, small_copy_size, weigh,
};
pub use encode::{Codec, EncodeSettings, Encoder, Encoders, FrameSink, Quality};
pub use error::MediaError;
pub use file::{MediaAddress, MediaFile, Token};
pub use filmstrip::{Filmstrip, StripLayout, StripOf, find_filmstrip, make_filmstrip};
pub use frame::{Alpha, Frame, PixelLayout, Pixels, Plane, PlaneShape, Rotation};
pub use lane::{Lane, OpenReader};
pub use matte::Matte;
pub use pipe::{SoftSubtitles, add_subtitles, one_picture, pipe_decoders, pipe_encoders};
pub use pool::{LanePool, PoolUse};
pub use poster::{Poster, find_poster, jpeg_filter, make_poster};
pub use rate::Rate;
pub use sound::{SoundInfo, SoundShelf, SoundSource};
pub use source::{
    Decoders, FrameReader, FrameSource, LaneOptions, LaneState, Read, SourceInfo, Taken, Wake,
    fitted,
};
pub use time::MediaTime;
pub use uncut_compat::trouble;
pub use uncut_model::MediaKind;
pub use waveform::{Peaks, Waveform, make_waveform, peaks, waveform_json};
