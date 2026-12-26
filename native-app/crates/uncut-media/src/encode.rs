//! The way into a file: what a platform's encoders have to do.

use std::path::PathBuf;
use std::sync::Arc;

use crate::{Frame, MediaError, PixelLayout, Rate};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    H264,
    Hevc,
    ProRes422,
    ProRes422Hq,
    ProRes4444,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quality {
    Draft,
    Standard,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoder {
    Hardware,
    Software,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EncodeSettings {
    /// A temporary file next to the target. The exporter renames it.
    pub path: PathBuf,
    pub size: (u32, u32),
    pub rate: Rate,
    pub codec: Codec,
    pub encoder: Encoder,
    pub quality: Quality,
    /// Bits a second. `None` is the quality's own setting.
    pub bitrate: Option<u64>,
    pub alpha: bool,
    pub sound: bool,
}

pub trait Encoders: Send + Sync {
    /// Asks the system once and remembers the answer.
    fn available(&self) -> Vec<(Codec, Encoder)>;
    fn open(&self, settings: &EncodeSettings) -> Result<Box<dyn FrameSink>, MediaError>;
}

/// Dropped before `finish`, it stops the encoder and deletes the file.
pub trait FrameSink: Send {
    /// What the compositor has to deliver.
    fn layout(&self) -> PixelLayout;
    /// Every frame once, in order, from 0. Blocks while the encoder is full.
    fn frame(&mut self, index: u64, picture: Arc<Frame>) -> Result<(), MediaError>;
    /// 48 kHz stereo, in order. The sink interleaves it with the pictures.
    fn sound(&mut self, samples: &[[f32; 2]]) -> Result<(), MediaError>;
    fn finish(self: Box<Self>) -> Result<(), MediaError>;
}
