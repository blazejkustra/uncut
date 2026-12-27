//! The small picture the library shows for a media (D12).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use uncut_compat::number;
use uncut_model::MediaColour;

use crate::cache::{Cached, file_key, tone_mapped};
use crate::colour::hdr_of;
use crate::probe::{image_input, stream_colour};
use crate::tools::{Input, Limits, Outcome, Tools, run};
use crate::{MediaError, MediaKind};

const TIME_LIMIT: Duration = Duration::from_secs(30);
const SMALLER: &str = "scale=480:-2";

/// What a poster is made of, and for which media of a project.
pub struct Poster<'a> {
    pub project: &'a Path,
    pub media_id: &'a str,
    pub path: &'a Path,
    pub kind: MediaKind,
    pub seconds: Option<f64>,
    /// The colour stored at import. Asked of ffprobe when it is missing.
    pub colour: Option<&'a MediaColour>,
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

/// The poster that was made of the file as it is now, if there is one. Starts no other program.
pub fn find_poster(poster: &Poster) -> Option<PathBuf> {
    let key = file_key(poster.path).ok()?;
    let from_hdr = tone_mapped(&key);
    let is_video = poster.kind == MediaKind::Video;
    let found = is_video.then(|| poster.cached(&from_hdr).find()).flatten();
    found.or_else(|| poster.cached(&key).find())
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
    let transfer = hdr_transfer(tools, poster.kind, poster.path, poster.colour);
    let mut key = file_key(poster.path)?;
    if transfer.is_some() {
        key = tone_mapped(&key);
    }
    let cached = poster.cached(&key);
    if cached.path().is_file() {
        return Ok(Some(cached.path()));
    }
    let temporary = cached.temporary()?;
    let drawn = draw(tools, poster, transfer.as_deref(), &temporary)
        .and_then(|()| Ok(cached.publish(&temporary)?));
    if let Err(error) = drawn {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(Some(cached.path()))
}

fn draw(
    tools: &Tools,
    poster: &Poster,
    hdr_transfer: Option<&str>,
    to: &Path,
) -> Result<(), MediaError> {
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
    let filter = match hdr_transfer {
        Some(transfer) if can_tone_map(tools) => format!("{SMALLER},{}", tone_map(transfer)),
        _ => SMALLER.into(),
    };
    let mut command = tools.ffmpeg_reading(input)?;
    command
        .args(["-v", "error", "-frames:v", "1", "-vf", &filter])
        .args(["-q:v", "4"])
        .arg(to);
    match run(command, &Limits::new(TIME_LIMIT, 0)) {
        Outcome::Done { code: 0, .. } if to.is_file() => Ok(()),
        Outcome::TimedOut => Err(MediaError::Stalled("ffmpeg")),
        _ => Err(MediaError::unreadable("no picture could be made of it")),
    }
}

/// The transfer curve of HDR footage, by its name.
pub(crate) fn hdr_transfer(
    tools: &Tools,
    kind: MediaKind,
    path: &Path,
    known: Option<&MediaColour>,
) -> Option<String> {
    if kind != MediaKind::Video {
        return None;
    }
    let asked = match known {
        Some(_) => None,
        None => stream_colour(tools, path),
    };
    let colour = known.or(asked.as_ref())?;
    hdr_of(colour)?;
    colour.transfer.clone()
}

pub(crate) fn tone_map(transfer: &str) -> String {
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
