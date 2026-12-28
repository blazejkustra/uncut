//! What an import asks about a file.

use std::fs;
use std::path::Path;

use uncut_model::MediaProbe;

use crate::bytes::{ByteSource, FileBytes};
use crate::probe::{Probe, ffprobe, probe_headers, svg};
use crate::tools::{Input, Tools};
use crate::{MediaError, MediaKind};

pub const VIDEO_EXTENSIONS: [&str; 12] = [
    "mp4", "mov", "m4v", "mkv", "webm", "avi", "mts", "m2ts", "mxf", "3gp", "insv", "lrv",
];
pub const AUDIO_EXTENSIONS: [&str; 10] = [
    "wav", "mp3", "m4a", "aac", "aif", "aiff", "flac", "ogg", "opus", "caf",
];
pub const IMAGE_EXTENSIONS: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "svg",
];

/// Whether the import of a folder takes this file. What is in it is probed all the same.
pub fn is_media_path(path: &Path) -> bool {
    has_extension(path, &VIDEO_EXTENSIONS)
        || has_extension(path, &AUDIO_EXTENSIONS)
        || is_image_path(path)
}

pub fn is_image_path(path: &Path) -> bool {
    has_extension(path, &IMAGE_EXTENSIONS)
}

/// What a file is by its name.
pub fn kind_by_name(path: &Path) -> Option<MediaKind> {
    match path {
        _ if has_extension(path, &VIDEO_EXTENSIONS) => Some(MediaKind::Video),
        _ if has_extension(path, &AUDIO_EXTENSIONS) => Some(MediaKind::Audio),
        _ if is_image_path(path) => Some(MediaKind::Image),
        _ => None,
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|extension| {
        extensions
            .iter()
            .any(|known| known.eq_ignore_ascii_case(extension))
    })
}

/// ffmpeg reads "shot%d.png" as many files. For a picture, say that it is one. The reader that
/// takes this option knows no containers, which GIF and HEIC are.
pub(crate) fn image_input(path: &Path) -> Input {
    if is_image_path(path) && !has_extension(path, &["gif", "heic"]) {
        Input::new(path).with(["-f", "image2", "-pattern_type", "none"])
    } else {
        Input::new(path)
    }
}

/// Why a path can't be imported, before anything in the file is read.
pub fn check_path(path: &Path) -> Result<(), &'static str> {
    if !path.is_absolute() {
        return Err("Not an absolute path.");
    }
    match fs::metadata(path) {
        Err(_) => Err("The file doesn't exist."),
        Ok(metadata) if metadata.is_dir() => Err("There is no footage in this folder."),
        Ok(metadata) if !metadata.is_file() => Err("Not a regular file."),
        Ok(_) => Ok(()),
    }
}

/// Everything an import needs to know about a file: its headers, ffprobe's answer where the
/// headers say too little, and the colour of a video.
pub fn probe_file(tools: &Tools, path: &Path) -> Result<Probe, MediaError> {
    let mut probe = probe_with_length(tools, path)?;
    if probe.kind == MediaKind::Video && probe.colour.is_none() {
        probe.colour = ffprobe::stream_colour(tools, path);
    }
    Ok(probe)
}

/// Whether a file is a picture, a video or a sound by its name and by what is in it. ffprobe takes
/// some texts for a video or a list of files, so it isn't asked about a text.
pub fn is_really_media(tools: &Tools, path: &Path) -> bool {
    let is_file = check_path(path).is_ok() && is_media_path(path);
    let is_svg = has_extension(path, &["svg"]);
    is_file && (is_svg || !is_text(path)) && probe_with_length(tools, path).is_ok()
}

/// A file that can't be read counts as one.
fn is_text(path: &Path) -> bool {
    let Ok(file) = FileBytes::open(path) else {
        return true;
    };
    let mut head = [0; 4096];
    let count = file.read_up_to(0, &mut head);
    count.map_or(true, |count| !head[..count].contains(&0))
}

fn probe_with_length(tools: &Tools, path: &Path) -> Result<Probe, MediaError> {
    let probe = match probe_natively(path) {
        Err(MediaError::Unsupported(reason)) => {
            ffprobe::probe(tools, path).ok_or_else(|| why_not_read(path, reason))?
        }
        probe => probe?,
    };
    if probe.kind == MediaKind::Image || probe.has_length() {
        return Ok(probe);
    }
    ffprobe::probe(tools, path)
        .filter(Probe::has_length)
        .ok_or_else(|| MediaError::unreadable("its length couldn't be read"))
}

fn why_not_read(path: &Path, reason: String) -> MediaError {
    if fs::metadata(path).is_ok_and(|file| file.len() == 0) {
        MediaError::unreadable("it's empty")
    } else if is_media_path(path) {
        MediaError::unreadable("it may be damaged or not finished")
    } else {
        MediaError::Unsupported(reason)
    }
}

fn probe_natively(path: &Path) -> Result<Probe, MediaError> {
    if has_extension(path, &["svg"]) {
        probe_svg(path)
    } else {
        probe_headers(&FileBytes::open(path)?)
    }
}

fn probe_svg(path: &Path) -> Result<Probe, MediaError> {
    if fs::metadata(path)?.len() > svg::MAX_SVG_BYTES {
        return Err(MediaError::unreadable("the SVG file is over 10 MB"));
    }
    svg::probe(&String::from_utf8_lossy(&fs::read(path)?))
}

/// The sentence an import shows for a file it can't use.
pub fn describe_failure(error: &MediaError) -> String {
    match error {
        MediaError::NotFound(_) => "The file doesn't exist.".into(),
        MediaError::Unsupported(_) => "Uncut can't read this kind of file yet.".into(),
        MediaError::Unreadable(reason) | MediaError::Decoder(reason) => {
            format!("The file couldn't be read: {reason}.")
        }
        other => other.to_string(),
    }
}

/// A probe as a project stores it: the picture's size as shown, the length in project frames.
pub fn project_probe(probe: &Probe, project_fps: f64) -> MediaProbe {
    let is_turned = matches!(probe.rotation, Some(90 | 270));
    let (width, height) = if is_turned {
        (probe.height, probe.width)
    } else {
        (probe.width, probe.height)
    };
    let side = |side: Option<u32>| side.filter(|side| *side > 0).map(f64::from);
    let length = probe.duration_seconds.filter(|seconds| *seconds > 0.0);
    let frames = length.filter(|_| probe.kind != MediaKind::Image);
    let mut stored = MediaProbe::new();
    stored.frames = frames.map(|seconds| (seconds * project_fps).floor().max(1.0));
    stored.fps = probe.fps_value.filter(|fps| *fps > 0.0);
    stored.width = side(width);
    stored.height = side(height);
    stored.has_audio = Some(probe.has_audio);
    stored.colour = probe.colour.clone();
    stored
}
