//! What an export and the process that does it tell each other: the order as the first line of its
//! input, and a line of its output for everything that happens. The end of its input stops it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uncut_engine::ExportSettings;
use uncut_media::{Codec, Encoder, Quality};
use uncut_model::{JsonField, Project};
use uncut_protocol::{ExportCodec, ExportEncoder, ExportQuality, ExportStep};

use super::review_page::page_of;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct WorkOrder {
    /// The folder of the project, which its media paths may start from.
    pub folder: PathBuf,
    pub project: Value,
    pub output: PathBuf,
    pub overwrite: bool,
    pub size: (u32, u32),
    pub fps: Option<f64>,
    pub codec: ExportCodec,
    pub encoder: ExportEncoder,
    pub quality: ExportQuality,
    pub bitrate: Option<u64>,
    pub alpha: bool,
    pub sound: bool,
    pub target_lufs: Option<f64>,
    pub motion_blur: Option<(u16, f64)>,
    pub burn_captions: bool,
    /// A file beside the video, and what is in it.
    pub subtitles_file: Option<(PathBuf, String)>,
    /// A track in the video as SRT, and its language.
    pub subtitle_track: Option<(String, String)>,
    /// The output is a page for a reviewer, which has to know this.
    pub review: Option<Value>,
    /// Nothing is saved: only how large the file becomes is asked for.
    pub is_measured: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub(super) enum Told {
    Preparing {
        step: ExportStep,
    },
    Rendering {
        /// 0 to 1.
        progress: f64,
        eta: Option<Duration>,
    },
    Done {
        encoder: ExportEncoder,
        warnings: Vec<String>,
    },
    Measured {
        bytes: u64,
    },
    Cancelled,
    Failed {
        message: String,
        at: Stage,
    },
}

/// Where an export failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Stage {
    NoFfmpeg,
    /// The settings and the length.
    Measure,
    MissingMedia,
    /// The graphics.
    Rasterise,
    Shader,
    Loudness,
    #[default]
    Encode,
    Move,
    Unknown,
}

impl WorkOrder {
    /// The settings, and an error when the project can't be read.
    pub fn settings(self) -> Result<(PathBuf, ExportSettings), String> {
        let project = Project::from_value(self.project).map_err(|error| error.to_string())?;
        let settings = ExportSettings {
            project: Arc::new(project),
            range: None,
            output: self.output,
            overwrite: self.overwrite,
            size: self.size,
            fps: self.fps,
            codec: codec_of(self.codec),
            encoder: encoder_of(self.encoder),
            quality: quality_of(self.quality),
            bitrate: self.bitrate,
            alpha: self.alpha,
            sound: self.sound,
            target_lufs: self.target_lufs,
            motion_blur: self.motion_blur,
            burn_captions: self.burn_captions,
            soft_subtitles: self.subtitle_track,
            page: self.review.as_ref().map(page_of),
        };
        Ok((self.folder, settings))
    }
}

pub(super) fn codec_of(codec: ExportCodec) -> Codec {
    match codec {
        ExportCodec::H264 => Codec::H264,
        ExportCodec::Hevc => Codec::Hevc,
        ExportCodec::Prores422 => Codec::ProRes422,
        ExportCodec::Prores422hq => Codec::ProRes422Hq,
        ExportCodec::Prores4444 => Codec::ProRes4444,
    }
}

pub(super) fn encoder_of(encoder: ExportEncoder) -> Encoder {
    match encoder {
        ExportEncoder::Hardware => Encoder::Hardware,
        ExportEncoder::Software => Encoder::Software,
    }
}

pub(super) fn name_of(encoder: Encoder) -> ExportEncoder {
    match encoder {
        Encoder::Hardware => ExportEncoder::Hardware,
        Encoder::Software => ExportEncoder::Software,
    }
}

fn quality_of(quality: ExportQuality) -> Quality {
    match quality {
        ExportQuality::Draft => Quality::Draft,
        ExportQuality::Standard => Quality::Standard,
        ExportQuality::High => Quality::High,
    }
}
