//! What an export is asked for and what it tells.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use uncut_media::{Codec, Encoder, Quality};
use uncut_model::Project;

/// Resolved by the service layer: presets, sizes and defaults are already applied.
#[derive(Clone)]
pub struct ExportSettings {
    pub project: Arc<Project>,
    /// Frames of the edit. `None` is all of it.
    pub range: Option<Range<f64>>,
    pub output: PathBuf,
    pub overwrite: bool,
    pub size: (u32, u32),
    /// `None` is the project's.
    pub fps: Option<f64>,
    pub codec: Codec,
    pub encoder: Encoder,
    pub quality: Quality,
    pub bitrate: Option<u64>,
    pub alpha: bool,
    /// `None` leaves the mix as it is, behind the limiter.
    pub target_lufs: Option<f64>,
    /// Sub-frames per frame and the shutter in degrees. `None` draws none.
    pub motion_blur: Option<(u16, f64)>,
    pub burn_captions: bool,
    /// The subtitles as text, and their ISO 639-2 language, for a soft track.
    pub soft_subtitles: Option<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct ExportProgress {
    pub step: ExportStep,
    pub done: u64,
    pub total: u64,
    pub eta: Option<Duration>,
}

/// The names of `ExportJob.step` in the protocol, and `Rendering`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportStep {
    Sound,
    Graphics,
    Shaders,
    Loudness,
    Reverse,
    Vision,
    Rendering,
}

#[derive(Clone, Debug)]
pub struct ExportReport {
    pub encoder: Encoder,
    pub frames: u64,
    pub loudness_gain_db: Option<f64>,
    pub warnings: Vec<String>,
}
