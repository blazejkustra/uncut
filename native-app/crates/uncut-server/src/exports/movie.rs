//! Videos that Uncut draws for itself, of a project that is nowhere on the timeline. They wait for
//! no export and are no job of their own.

use std::path::PathBuf;

use serde_json::Value;
use uncut_media::Cancel;
use uncut_media::tools::Tools;
use uncut_protocol::{ExportCodec, ExportEncoder, ExportQuality};

use super::child::{self, Patience};
use super::order::{Told, WorkOrder};

/// The program that draws exports, and where it finds its tools.
#[derive(Clone)]
pub(crate) struct Drawer {
    pub program: PathBuf,
    pub tools: Tools,
}

pub(crate) struct Movie {
    pub folder: PathBuf,
    pub project: Value,
    pub output: PathBuf,
    pub size: (u32, u32),
}

impl Drawer {
    /// `drawn` hears which share of the pictures is there. No file is left after a failure.
    pub fn draw(
        &self,
        movie: Movie,
        cancel: &Cancel,
        mut drawn: impl FnMut(f64),
    ) -> Result<(), String> {
        let order = WorkOrder {
            folder: movie.folder,
            project: movie.project,
            output: movie.output,
            overwrite: false,
            size: movie.size,
            fps: None,
            codec: ExportCodec::H264,
            encoder: ExportEncoder::Hardware,
            quality: ExportQuality::High,
            bitrate: None,
            alpha: false,
            sound: false,
            target_lufs: None,
            motion_blur: None,
            burn_captions: false,
            subtitles_files: Vec::new(),
            subtitle_tracks: Vec::new(),
            review: None,
            is_measured: false,
        };
        let news = |told| {
            if let Told::Rendering { progress, .. } = told {
                drawn(progress);
            }
        };
        match child::run(
            &self.program,
            &self.tools.path(),
            &order,
            cancel,
            Patience::default(),
            news,
        ) {
            Told::Failed { message, .. } => Err(message),
            Told::Cancelled => Err("Cancelled.".into()),
            _ => Ok(()),
        }
    }
}
