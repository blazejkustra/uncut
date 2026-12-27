//! The small picture the library shows for a media (D12).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use uncut_compat::number;

use crate::cache::{Cached, drawn_of_video, file_key, tone_mapped};
use crate::colour::Hdr;
use crate::probe::image_input;
use crate::tools::{Input, Limits, Outcome, Tools, run};
use crate::{MediaAddress, MediaError, MediaFile, MediaKind};

const TIME_LIMIT: Duration = Duration::from_secs(30);
const SMALLER: &str = "scale=480:-2";
/// How every reader takes the numbers in a JPEG.
const AS_JPEG: &str = "out_color_matrix=bt601:out_range=pc";

/// What a poster is made of, and for which media of a project.
pub struct Poster<'a> {
    pub project: &'a Path,
    pub media_id: &'a str,
    pub path: &'a Path,
    pub kind: MediaKind,
    pub seconds: Option<f64>,
}

impl<'a> Poster<'a> {
    fn cached(&self, key: &'a str) -> Cached<'a> {
        Cached {
            folder: self.project.join(".cache").join("thumbs"),
            id: self.media_id,
            key,
            extension: "jpg",
        }
    }
}

/// The poster that was made of the file as it is now, if there is one, also by the TypeScript app.
/// Starts no other program.
pub fn find_poster(poster: &Poster) -> Option<PathBuf> {
    let key = file_key(poster.path).ok()?;
    let of_video = [drawn_of_video(&key), tone_mapped(&key)];
    let is_video = poster.kind == MediaKind::Video;
    let mut keys = of_video.iter().filter(|_| is_video).chain([&key]);
    keys.find_map(|key| poster.cached(key).find())
}

/// Makes the poster of a video or an image and returns its path. One of the same version of the
/// file is kept. Nothing for a sound, and for an SVG, which ffmpeg can't read.
pub fn make_poster(tools: &Tools, poster: &Poster) -> Result<Option<PathBuf>, MediaError> {
    let is_svg = poster
        .path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    if poster.kind == MediaKind::Audio || is_svg {
        return Ok(None);
    }
    let mut key = file_key(poster.path)?;
    if poster.kind == MediaKind::Video {
        key = drawn_of_video(&key);
    }
    let cached = poster.cached(&key);
    if cached.path().is_file() {
        return Ok(Some(cached.path()));
    }
    let temporary = cached.temporary()?;
    let drawn = draw(tools, poster, &temporary).and_then(|()| Ok(cached.publish(&temporary)?));
    if let Err(error) = drawn {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(Some(cached.path()))
}

fn draw(tools: &Tools, poster: &Poster, to: &Path) -> Result<(), MediaError> {
    let input = if poster.kind == MediaKind::Image {
        image_input(poster.path)
    } else {
        let at = (poster.seconds.unwrap_or(0.0) / 3.0).min(1.0);
        let mut options = vec!["-ss".to_string(), number::to_fixed(at, 3)];
        if cfg!(target_os = "macos") {
            options.splice(0..0, ["-hwaccel".into(), "videotoolbox".into()]);
        }
        Input::new(poster.path).with(options)
    };
    let extension = poster.path.extension();
    let is_heic = extension.is_some_and(|extension| extension.eq_ignore_ascii_case("heic"));
    if is_heic && draw_of_tiles(tools, poster.path, to).is_ok() {
        return Ok(());
    }
    let filter = jpeg_filter(tools, poster.path, SMALLER);
    let mut command = tools.ffmpeg_reading(input)?;
    command
        .args(["-v", "error", "-frames:v", "1", "-vf", &filter])
        .args(["-q:v", "4"])
        .arg(to);
    run_to(command, to)
}

/// The photos of an iPhone are a grid of tiles. ffmpeg takes no `-vf` for one.
fn draw_of_tiles(tools: &Tools, photo: &Path, to: &Path) -> Result<(), MediaError> {
    let mut command = tools.ffmpeg_reading(image_input(photo))?;
    let filter = format!("[0:g:0]{SMALLER}:{AS_JPEG}[small]");
    command
        .args(["-v", "error", "-filter_complex", &filter])
        .args(["-map", "[small]", "-frames:v", "1", "-q:v", "4"])
        .arg(to);
    run_to(command, to)
}

fn run_to(command: Command, to: &Path) -> Result<(), MediaError> {
    match run(command, &Limits::new(TIME_LIMIT, 0)) {
        Outcome::Done { code: 0, .. } if to.is_file() => Ok(()),
        Outcome::TimedOut => Err(MediaError::Stalled("ffmpeg")),
        _ => Err(MediaError::unreadable("no picture could be made of it")),
    }
}

/// A `scale` of ffmpeg with what gives the JPEG after it the colours that the preview shows.
pub fn jpeg_filter(tools: &Tools, path: &Path, scale: &str) -> String {
    let file = MediaFile::open(&MediaAddress::File(path.to_path_buf()), tools);
    let video = file
        .iter()
        .filter(|file| file.probe().kind == MediaKind::Video);
    let Some(info) = video.filter_map(|file| file.info()).next() else {
        return format!("{scale}:{AS_JPEG}");
    };
    if let Some(hdr) = info.colour.hdr().filter(|_| can_tone_map(tools)) {
        let toned = tone_map(hdr);
        return format!("{scale},{toned},scale=in_color_matrix=bt709:{AS_JPEG}");
    }
    let matrix = info.colour.scaler_matrix(info.size);
    format!("{scale}:in_color_matrix={matrix}:{AS_JPEG}")
}

pub(crate) fn tone_map(hdr: Hdr) -> String {
    let transfer = hdr.name();
    format!(
        "scale=in_transfer={transfer}:in_primaries=bt2020:out_transfer=bt709:\
         out_primaries=bt709:out_color_matrix=bt709:out_range=tv:intent=perceptual"
    )
}

/// ffmpeg 8 and later manage colours in their scaler.
pub(crate) fn can_tone_map(tools: &Tools) -> bool {
    static KNOWN: Mutex<BTreeMap<PathBuf, bool>> = Mutex::new(BTreeMap::new());
    let Ok(ffmpeg) = tools.ffmpeg() else {
        return false;
    };
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    *known.entry(ffmpeg.to_path_buf()).or_insert_with(|| {
        let help = tools.ffmpeg_help("filter=scale").ok().and_then(|command| {
            run(command, &Limits::new(Duration::from_secs(10), 256 * 1024)).success()
        });
        let help = String::from_utf8_lossy(&help.unwrap_or_default()).into_owned();
        help.contains("out_transfer") && help.contains("intent")
    })
}
