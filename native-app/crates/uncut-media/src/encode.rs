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

impl Codec {
    pub const ALL: [Self; 5] = [
        Self::H264,
        Self::Hevc,
        Self::ProRes422,
        Self::ProRes422Hq,
        Self::ProRes4444,
    ];

    pub fn is_prores(self) -> bool {
        matches!(self, Self::ProRes422 | Self::ProRes422Hq | Self::ProRes4444)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::ProRes422 => "ProRes 422",
            Self::ProRes422Hq => "ProRes 422 HQ",
            Self::ProRes4444 => "ProRes 4444",
        }
    }

    /// Of the file it is saved in.
    pub fn extension(self) -> &'static str {
        if self.is_prores() { "mov" } else { "mp4" }
    }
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

/// The bitrate of HEVC, in bits for every pixel of every picture.
const HEVC_BITS: [(Quality, f64); 3] = [
    (Quality::Draft, 0.04),
    (Quality::Standard, 0.06),
    (Quality::High, 0.1),
];

impl EncodeSettings {
    /// What HEVC aims at without a bitrate of its own: in steps of 0.1 Mb/s, and at least one.
    pub fn usual_bitrate(&self) -> u64 {
        let bits = HEVC_BITS
            .iter()
            .find(|(quality, _)| *quality == self.quality);
        let bits = bits.map_or(0.1, |(_, bits)| *bits);
        let pixels = f64::from(self.size.0) * f64::from(self.size.1);
        let tenths = (pixels * self.rate.per_second() * bits / 1e5).round();
        (tenths as u64 * 100_000).max(1_000_000)
    }

    /// How many pictures the Mac's encoder makes from one that can be decoded on its own to the
    /// next. In a calm video those are nearly all of the file, so Draft and Standard have as few as
    /// x264, which makes High.
    pub fn group_on_the_mac(&self) -> u32 {
        let is_below_high = self.codec == Codec::H264 && self.quality != Quality::High;
        match self.bitrate {
            None if is_below_high => 250,
            _ => 12,
        }
    }

    /// Of AAC.
    pub fn sound_bitrate(&self) -> u32 {
        match self.quality {
            Quality::Draft => 128_000,
            Quality::Standard | Quality::High => 192_000,
        }
    }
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
