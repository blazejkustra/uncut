//! Small copies of footage that is heavy to decode: 4K, HEVC, HDR and high bitrates. A keyframe comes
//! every ten frames, so that any frame is near one. The video chips write HEVC: leaves, grass and
//! water keep far more in it than in as many bits of H.264.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::leftovers::remove_unfinished;
use super::{keep_on_disk, run_telling};
use crate::cache::{Cached, file_key, tone_mapped};
use crate::colour::{Hdr, UNSPECIFIED};
use crate::pipe::with_libx264;
use crate::poster::{can_tone_map, tone_map};
use crate::tools::{Input, Reins, Tools};
use crate::{MediaAddress, MediaError, MediaFile, MediaKind, SourceInfo, fitted};

/// The longer side.
const SIZE: u32 = 1280;
const HEAVY_BITRATE: f64 = 30e6;
/// Codecs in which most frames need others.
const LONG_GOP: [&str; 7] = ["h264", "hevc", "mpeg2video", "mpeg4", "vp8", "vp9", "av1"];
/// From here on a video that doesn't name its colours counts as HD, and its copy no longer would.
const HD_LINES: u32 = 720;

/// Without it ffmpeg moves every picture to the nearest whole number of frames.
const TIME_STEP: &str = "1/90000";

/// Tones every pixel in a colour of its own, where ffmpeg would take that of a neighbour.
const FULL_COLOUR: &str = "bicubic+accurate_rnd+full_chroma_int+full_chroma_inp";
const SOUND: &str = "-c:a aac -aac_coder fast -b:a 160k";
const CONTAINER: &str = "-movflags +faststart -f mp4";
/// The share of the work that is done once the pictures are drawn.
const DRAWN: f64 = 0.95;

/// The most bits a second of a small copy may take at 1280x720 and 30 pictures: with the sound about
/// 2 GB an hour.
pub const SMALL_COPY_BITS: f64 = 4.2e6;
const PIXELS_OF_THAT: f64 = 1280.0 * 720.0 * 30.0;

/// How many times `SMALL_COPY_BITS` the small copy of a video may take. Twice the pictures need far
/// less than twice the bits: each is closer to the one before.
pub fn small_copy_scale(info: &SourceInfo) -> f64 {
    let (width, height) = small_copy_size(info.size);
    let seconds = info.end.minus(info.first).seconds();
    let rate = if seconds > 0.0 {
        info.frames as f64 / seconds
    } else {
        30.0
    };
    (f64::from(width) * f64::from(height) * rate / PIXELS_OF_THAT).sqrt()
}

/// What small copies are made with.
#[derive(Clone, Copy, Debug)]
pub struct Makers<'a> {
    pub tools: &'a Tools,
    /// Goes first, when this computer has one.
    pub drawer: Option<&'a Drawer>,
}

/// A program that draws the pictures of a small copy on the GPU. It is called with its argument,
/// the footage and the file to write, and tells the seconds it has written as ffmpeg does.
#[derive(Clone, Debug)]
pub struct Drawer {
    pub program: PathBuf,
    pub argument: &'static str,
}

/// The size of the small copy of a video that is shown at `shown`.
pub fn small_copy_size(shown: (u32, u32)) -> (u32, u32) {
    let (width, height) = fitted(shown, Some((SIZE, SIZE))).unwrap_or(shown);
    ((width & !1).max(2), (height & !1).max(2))
}

/// What decides whether a video gets a small copy, and how one is made.
#[derive(Clone, Debug, PartialEq)]
pub struct Weight {
    pub needs_copy: bool,
    pub seconds: f64,
    hdr: Option<Hdr>,
    is_untagged_hd: bool,
    /// In a second.
    most_bits: f64,
}

/// Reads the headers of a video.
pub fn weigh(tools: &Tools, path: &Path) -> Result<Weight, MediaError> {
    let file = MediaFile::open(&MediaAddress::File(path.to_path_buf()), tools)?;
    let info = file
        .info()
        .filter(|_| file.probe().kind == MediaKind::Video)
        .ok_or_else(|| MediaError::unsupported("it has no moving pictures"))?;
    let hdr = info.colour.hdr();
    let seconds = file.probe().duration_seconds.unwrap_or(0.0);
    let is_heavy = is_heavy(&Load {
        size: info.size,
        codec: file.probe().video_codec.as_deref().unwrap_or_default(),
        bitrate: fs::metadata(path)?.len() as f64 * 8.0 / seconds.max(f64::MIN_POSITIVE),
    });
    let is_read_through_a_pipe = file.index().is_none();
    Ok(Weight {
        needs_copy: !file.has_alpha() && (hdr.is_some() || is_heavy || is_read_through_a_pipe),
        seconds,
        hdr,
        is_untagged_hd: hdr.is_none()
            && info.colour.matrix == UNSPECIFIED
            && info.size.1 >= HD_LINES,
        most_bits: SMALL_COPY_BITS * small_copy_scale(info),
    })
}

struct Load<'a> {
    size: (u32, u32),
    codec: &'a str,
    bitrate: f64,
}

fn is_heavy(load: &Load) -> bool {
    let (width, height) = load.size;
    width.min(height) >= 1800
        || width.max(height) >= 3200
        || load.codec == "hevc"
        || (LONG_GOP.contains(&load.codec) && load.bitrate > HEAVY_BITRATE)
}

impl Weight {
    /// The key of a copy of the file as it is now.
    pub fn key(&self, path: &Path) -> Result<String, MediaError> {
        let key = file_key(path)?;
        Ok(match self.hdr {
            Some(_) => tone_mapped(&key),
            None => key,
        })
    }

    /// HDR is toned down before it is made smaller, the order in which exports draw it. Small videos
    /// aren't enlarged: one without tags would pass for HD.
    fn filter(&self, tools: &Tools) -> String {
        let mut steps = Vec::new();
        if let Some(hdr) = self.hdr
            && can_tone_map(tools)
        {
            let toned = tone_map(match hdr {
                Hdr::Hlg => "arib-std-b67",
                Hdr::Pq => "smpte2084",
            });
            steps.push(format!("{toned}:flags={FULL_COLOUR}"));
        }
        steps.push(format!(
            "scale=w='min({SIZE},iw)':h='min({SIZE},ih)':\
             force_original_aspect_ratio=decrease:force_divisible_by=2"
        ));
        steps.push("format=yuv420p".into());
        if self.is_untagged_hd {
            steps.push("setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709".into());
        }
        steps.join(",")
    }
}

/// The small copy of a video of a project.
pub struct SmallCopy<'a> {
    pub project: &'a Path,
    pub media_id: &'a str,
    pub path: &'a Path,
    /// `Weight::key` of the file that the copy stands for.
    pub key: &'a str,
}

impl SmallCopy<'_> {
    pub fn folder(project: &Path) -> PathBuf {
        project.join(".cache/proxies")
    }

    pub fn name(&self) -> String {
        self.cached().name()
    }

    /// Where the finished copy is, if there is one.
    pub fn find(&self) -> Option<PathBuf> {
        self.cached().find()
    }

    fn cached(&self) -> Cached<'_> {
        Cached {
            folder: Self::folder(self.project),
            id: self.media_id,
            key: self.key,
            extension: "mp4",
        }
    }
}

/// Makes the copy and tells how much of it is done, from 0 to 1. Blocks.
pub fn make_small_copy(
    makers: &Makers,
    copy: &SmallCopy,
    weight: &Weight,
    reins: &Reins,
    on_progress: &mut dyn FnMut(f64),
) -> Result<PathBuf, MediaError> {
    makers.tools.ffmpeg()?;
    let cached = copy.cached();
    let temporary = cached.temporary()?;
    let made = draw(makers, copy, weight, &temporary, reins, on_progress)
        .and_then(|()| check_unchanged(copy, weight))
        .and_then(|()| Ok(keep_on_disk(&temporary)?))
        .and_then(|()| Ok(cached.publish(&temporary)?));
    if let Err(error) = made {
        remove_unfinished(&temporary);
        return Err(error);
    }
    Ok(cached.path())
}

fn check_unchanged(copy: &SmallCopy, weight: &Weight) -> Result<(), MediaError> {
    if weight.key(copy.path)? == copy.key {
        return Ok(());
    }
    Err(MediaError::unreadable(
        "the footage changed while it was being copied",
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoder {
    VideoToolbox,
    X264,
}

/// The video chips may refuse: they don't know the codec, or nobody may use them now.
fn draw(
    makers: &Makers,
    copy: &SmallCopy,
    weight: &Weight,
    to: &Path,
    reins: &Reins,
    on_progress: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let share = |seconds: f64| (seconds / weight.seconds.max(0.001)).min(1.0);
    if let Some(drawer) = makers.drawer {
        let mut tell = |seconds: f64| on_progress(share(seconds) * DRAWN);
        let drawn = draw_on_gpu(makers.tools, drawer, copy, to, reins, &mut tell);
        if matches!(drawn, Ok(()) | Err(MediaError::Cancelled)) {
            return drawn;
        }
    }
    let mut tell = |seconds: f64| on_progress(share(seconds));
    let mut attempt = |tools: &Tools, encoder| {
        let command = arguments(tools, copy.path, weight, encoder, to)?;
        run_telling(command, reins, &mut tell)
    };
    if cfg!(target_os = "macos") {
        let drawn = attempt(makers.tools, Encoder::VideoToolbox);
        if matches!(drawn, Ok(()) | Err(MediaError::Cancelled)) {
            return drawn;
        }
    }
    let software = with_libx264(makers.tools).ok_or(MediaError::MissingTool("libx264"))?;
    attempt(&software, Encoder::X264)
}

/// The pictures first, then ffmpeg puts the sound beside them.
fn draw_on_gpu(
    tools: &Tools,
    drawer: &Drawer,
    copy: &SmallCopy,
    to: &Path,
    reins: &Reins,
    on_seconds: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let pictures = copy.cached().temporary()?;
    let command = tools.other_program(&drawer.program)?;
    let drawn =
        draw_pictures(command, drawer, copy.path, &pictures, reins, on_seconds).and_then(|()| {
            run_telling(
                add_sound(tools, copy.path, &pictures, to)?,
                reins,
                &mut |_| {},
            )
        });
    remove_unfinished(&pictures);
    drawn
}

fn draw_pictures(
    mut command: Command,
    drawer: &Drawer,
    path: &Path,
    to: &Path,
    reins: &Reins,
    on_seconds: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    command.arg(drawer.argument).arg(path).arg(to);
    run_telling(command, reins, on_seconds)
}

/// Both keep their own times: they may begin later than the footage does.
fn add_sound(
    tools: &Tools,
    path: &Path,
    pictures: &Path,
    to: &Path,
) -> Result<Command, MediaError> {
    let pictures = Input::new(pictures).with(["-v", "error", "-copyts"]);
    let mut command = tools.ffmpeg_reading_both(pictures, Input::new(path))?;
    command.args("-map 0:v:0 -map 1:a:0? -c:v copy".split(' '));
    command.args(SOUND.split(' ')).args(CONTAINER.split(' '));
    command.arg(to);
    Ok(command)
}

fn arguments(
    tools: &Tools,
    path: &Path,
    weight: &Weight,
    encoder: Encoder,
    to: &Path,
) -> Result<Command, MediaError> {
    let mut input = Input::new(path).with(["-v", "error", "-progress", "pipe:1"]);
    if encoder == Encoder::VideoToolbox {
        input = input.with(["-hwaccel", "videotoolbox"]);
    }
    let mut command = tools.ffmpeg_reading(input)?;
    command
        .args(["-map", "0:v:0", "-map", "0:a:0?", "-vf"])
        .arg(weight.filter(tools));
    command.args(
        match encoder {
            Encoder::VideoToolbox => "-c:v hevc_videotoolbox -allow_sw 1 -tag:v hvc1",
            Encoder::X264 => "-c:v libx264 -preset veryfast -crf 15 -tune fastdecode",
        }
        .split(' '),
    );
    let most_bits = format!("{:.0}", weight.most_bits);
    if encoder == Encoder::X264 {
        command.args(["-maxrate", &most_bits]);
        command.args(["-bufsize", &format!("{:.0}", weight.most_bits * 2.0)]);
    } else {
        command.args(["-b:v", &most_bits]);
    }
    command.args("-threads 2 -g 10 -bf 0 -fps_mode passthrough".split(' '));
    command.args(["-enc_time_base", TIME_STEP]);
    command.args(SOUND.split(' ')).args(CONTAINER.split(' '));
    command.arg(to);
    Ok(command)
}

/// How long making one may take: far longer than any that still moves.
pub fn copy_time_limit(seconds: f64) -> Duration {
    Duration::from_secs(600) + Duration::from_secs_f64((seconds * 60.0).clamp(0.0, 1e7))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(size: (u32, u32), codec: &str, bitrate: f64) -> Load<'_> {
        Load {
            size,
            codec,
            bitrate,
        }
    }

    #[test]
    fn heavy_footage_is_large_or_hevc_or_long_gop_of_a_high_bitrate() {
        assert!(is_heavy(&load((3840, 2160), "prores", 1e6)));
        assert!(is_heavy(&load((3200, 1000), "h264", 1e6)));
        assert!(is_heavy(&load((1800, 1800), "h264", 1e6)));
        assert!(is_heavy(&load((640, 360), "hevc", 1e6)));
        assert!(is_heavy(&load((1920, 1080), "h264", 30.1e6)));
        assert!(!is_heavy(&load((1920, 1080), "h264", 30e6)));
        assert!(!is_heavy(&load((1920, 1080), "prores", 200e6)));
        assert!(!is_heavy(&load((3198, 1798), "h264", 1e6)));
    }

    #[test]
    fn hdr_is_toned_before_it_is_made_smaller() {
        let weight = Weight {
            needs_copy: true,
            seconds: 1.0,
            hdr: Some(Hdr::Hlg),
            is_untagged_hd: false,
            most_bits: 12e6,
        };
        let tools = Tools::from_environment();
        let filter = weight.filter(&tools);
        let (toned, scaled) = (filter.find("in_transfer"), filter.find("force_original"));
        assert!(toned.is_some() && toned < scaled, "{filter}");
    }
}
