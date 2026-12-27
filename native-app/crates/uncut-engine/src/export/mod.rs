//! Makes the video of a project: every picture at full quality from the originals, and the sound as
//! it is heard. The file gets its name only when it is complete.

mod edit;
mod loudness;
mod page;
mod pictures;
mod place;
mod scripts;
mod times;
mod traces;
mod write;

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use uncut_media::{
    Cancel, Codec, EncodeSettings, Encoder, Encoders, MediaError, Quality, SoftSubtitles,
    add_subtitles,
};
use uncut_model::Project;

use self::edit::Edit;
use self::page::into_page;
use self::place::{WorkFolder, put_in_place, replaces_media};
use self::times::Times;
use self::write::Job;
use crate::files::Files;
use crate::{EngineError, MediaLibrary, Platform};

pub use loudness::find_loudness_gain;
pub use page::Page;
pub use place::{clean_up_after, why_not_writable};
pub use traces::trace_mix;

const HARDWARE_FAILED: &str =
    "The hardware encoder failed on this Mac, so the software one made the video.";
const NO_SOFTWARE_ENCODER: &str = "The software encoder needs a system ffmpeg (brew install \
                                   ffmpeg), so the hardware encoder made the video.";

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
    pub sound: bool,
    /// `None` leaves the mix as it is, behind the limiter.
    pub target_lufs: Option<f64>,
    /// Sub-frames per frame and the shutter in degrees. `None` draws none.
    pub motion_blur: Option<(u16, f64)>,
    pub burn_captions: bool,
    /// The subtitles as text, and their ISO 639-2 language, for a soft track.
    pub soft_subtitles: Option<(String, String)>,
    /// The output is this page, with the video in it.
    pub page: Option<Page>,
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

/// Blocks until the file is in place. After an error or a cancel nothing is left on disk.
pub fn export(
    platform: &Platform,
    library: Arc<dyn MediaLibrary>,
    settings: &ExportSettings,
    progress: &mut dyn FnMut(ExportProgress),
    cancel: &Cancel,
) -> Result<ExportReport, EngineError> {
    let mut warnings = Vec::new();
    let edit = Edit::new(settings, library.as_ref(), &mut warnings)?;
    let output = settings.output.as_path();
    let media = edit.heard.project().media.iter();
    if replaces_media(output, media.map(|media| &media.id), library.as_ref()) {
        return Err(EngineError::Refused(would_replace_footage(output)));
    }
    let folder = WorkFolder::beside(output)?;
    let times = Times::new(edit.frames, edit.heard.project().canvas.fps, settings.fps);
    let mut job = Job {
        platform,
        files: Files::new(platform.tools.clone()),
        library,
        settings,
        edit,
        times,
        loudness_gain_db: None,
        cancel,
    };
    if let Some(target_lufs) = settings.target_lufs {
        progress(ExportProgress {
            step: ExportStep::Loudness,
            done: 0,
            total: 0,
            eta: None,
        });
        job.loudness_gain_db = job.find_loudness_gain(target_lufs)?;
    }
    let encoder = encoder_for(&platform.encoders, settings.codec, settings.encoder);
    let encoder = encoder.ok_or_else(|| {
        let codec = settings.codec.name();
        EngineError::Refused(format!("This ffmpeg can't make {codec} videos."))
    })?;
    if encoder != settings.encoder && encoder == Encoder::Hardware {
        warnings.push(NO_SOFTWARE_ENCODER.into());
    }
    let (file, encoder) = encode(&job, encoder, &folder, progress, &mut warnings)?;
    let mut file = with_subtitles(platform, settings, &folder, file)?;
    if let Some(page) = &settings.page {
        file = into_page(page, &file, folder.file("page.html"), cancel)?;
    }
    if cancel.is_cancelled() {
        return Err(EngineError::Cancelled);
    }
    put_in_place(&file, output, settings.overwrite)?;
    Ok(ExportReport {
        encoder,
        frames: times.pictures,
        loudness_gain_db: job.loudness_gain_db,
        warnings,
    })
}

/// The one asked for, or the only one there is.
pub fn encoder_for(
    encoders: &[Arc<dyn Encoders>],
    codec: Codec,
    wanted: Encoder,
) -> Option<Encoder> {
    let known = encoders.iter().flat_map(|encoders| encoders.available());
    let known: Vec<_> = known.collect();
    let other = match wanted {
        Encoder::Hardware => Encoder::Software,
        Encoder::Software => Encoder::Hardware,
    };
    let mut able = [wanted, other].into_iter();
    able.find(|encoder| known.contains(&(codec, *encoder)))
}

/// The file, and who made it. A hardware encoder may be listed and still refuse: then the software
/// one makes the whole video.
fn encode(
    job: &Job,
    encoder: Encoder,
    folder: &WorkFolder,
    progress: &mut dyn FnMut(ExportProgress),
    warnings: &mut Vec<String>,
) -> Result<(PathBuf, Encoder), EngineError> {
    let settings = job.settings;
    let path = folder.file(&format!("video.{}", settings.codec.extension()));
    let encode_settings = |encoder| EncodeSettings {
        path: path.clone(),
        size: settings.size,
        rate: job.times.rate,
        codec: settings.codec,
        encoder,
        quality: settings.quality,
        bitrate: settings.bitrate,
        alpha: settings.alpha,
        sound: settings.sound,
    };
    let made = job.write(&encode_settings(encoder), progress);
    let (made, encoder) = match made {
        Err(error) if encoder == Encoder::Hardware && is_of_encoder(&error) => {
            let software = Encoder::Software;
            let known = encoder_for(&job.platform.encoders, settings.codec, software);
            if known != Some(software) {
                return Err(error);
            }
            warnings.push(HARDWARE_FAILED.into());
            (job.write(&encode_settings(software), progress), software)
        }
        made => (made, encoder),
    };
    warnings.extend(made?);
    Ok((path, encoder))
}

fn is_of_encoder(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::Media {
            media: None,
            error: MediaError::Encoder(_) | MediaError::Unsupported(_),
        }
    )
}

fn with_subtitles(
    platform: &Platform,
    settings: &ExportSettings,
    folder: &WorkFolder,
    video: PathBuf,
) -> Result<PathBuf, EngineError> {
    let Some((text, language)) = &settings.soft_subtitles else {
        return Ok(video);
    };
    let failed = |error| EngineError::Media { media: None, error };
    let srt = folder.file("subtitles.srt");
    std::fs::write(&srt, text).map_err(|error| failed(error.into()))?;
    let subtitles = SoftSubtitles {
        srt: &srt,
        language,
        is_shown: !settings.burn_captions,
    };
    let to = folder.file(&format!("subtitled.{}", settings.codec.extension()));
    add_subtitles(&video, &subtitles, &to, &platform.tools).map_err(failed)?;
    Ok(to)
}

pub fn would_replace_footage(output: &Path) -> String {
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    format!(
        "Saving as {name} would replace footage this project uses. Choose another name or folder."
    )
}
