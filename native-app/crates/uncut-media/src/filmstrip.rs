//! The frames the timeline draws along a video, in one picture, under the names the TypeScript app
//! gives them, so that a project's strips stay valid.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uncut_model::MediaColour;

use crate::cache::{Cached, file_key, tone_mapped};
use crate::poster::{can_tone_map, hdr_transfer, tone_map};
use crate::probe::probe_file;
use crate::tools::{Group, Input, Tools};
use crate::{Cancel, MediaError, MediaKind};

const TILE_HEIGHT: u32 = 64;
const COLUMNS: u32 = 10;
const MOST_TILES: u32 = 1000;
/// A clip seen from close up has a new frame every half second.
const LEAST_INTERVAL: f64 = 0.5;
const TIME_LIMIT: Duration = Duration::from_secs(600);
const EXIT_CHECK: Duration = Duration::from_millis(20);
/// Footage with more bits a second than this is decoded by its keyframes only.
const HEAVY_BITRATE: f64 = 30e6;

/// Which strip, for which media of a project.
pub struct StripOf<'a> {
    pub project: &'a Path,
    pub media_id: &'a str,
    pub path: &'a Path,
    pub seconds: f64,
    /// The colour stored at import. Asked of ffprobe when it is missing.
    pub colour: Option<&'a MediaColour>,
}

/// How the frames lie in the picture of a strip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripLayout {
    version: u32,
    /// Seconds from one frame to the next.
    pub interval: f64,
    pub count: u32,
    pub cols: u32,
    pub rows: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub seconds: f64,
}

/// A JPEG with the frames of a video, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Filmstrip {
    pub picture: PathBuf,
    pub layout: StripLayout,
}

struct Grid {
    interval: f64,
    count: u32,
    rows: u32,
}

impl Grid {
    fn of(seconds: f64) -> Self {
        let half_seconds = (seconds / f64::from(MOST_TILES) * 2.0).ceil();
        let interval = (half_seconds / 2.0).max(LEAST_INTERVAL);
        let count = ((seconds / interval).ceil() as u32).clamp(1, MOST_TILES);
        Self {
            interval,
            count,
            rows: count.div_ceil(COLUMNS),
        }
    }

    fn layout(&self, (width, height): (u32, u32), seconds: f64) -> Option<StripLayout> {
        let is_whole = width > 0 && width % COLUMNS == 0 && height % self.rows == 0;
        is_whole.then(|| StripLayout {
            version: 1,
            interval: self.interval,
            count: self.count,
            cols: COLUMNS,
            rows: self.rows,
            tile_width: width / COLUMNS,
            tile_height: height / self.rows,
            seconds,
        })
    }
}

impl StripLayout {
    /// Where the frame nearest to a time in the source starts in the picture.
    pub fn tile_at(&self, seconds: f64) -> (u32, u32) {
        let last = self.count.saturating_sub(1);
        let index = (seconds / self.interval).max(0.0).round() as u32;
        let index = index.min(last);
        (
            index % self.cols * self.tile_width,
            index / self.cols * self.tile_height,
        )
    }

    fn fits(&self, (width, height): (u32, u32)) -> bool {
        self.version == 1
            && self.interval > 0.0
            && self.cols > 0
            && self.cols.checked_mul(self.tile_width) == Some(width)
            && self.rows.checked_mul(self.tile_height) == Some(height)
            && u64::from(self.count) <= u64::from(self.cols) * u64::from(self.rows)
    }
}

impl<'a> StripOf<'a> {
    fn cached(&self, key: &'a str, extension: &'static str) -> Cached<'a> {
        Cached {
            folder: self.project.join(".cache").join("filmstrips"),
            id: self.media_id,
            key,
            extension,
        }
    }

    fn find(&self, key: &'a str) -> Option<Filmstrip> {
        let picture = self.cached(key, "jpg").find()?;
        let layout: StripLayout = serde_json::from_slice(&self.cached(key, "json").read()?).ok()?;
        layout
            .fits(jpeg_size(&picture)?)
            .then_some(Filmstrip { picture, layout })
    }
}

/// The strip that was made of the file as it is now, if there is one. Starts no other program.
pub fn find_filmstrip(of: &StripOf) -> Option<Filmstrip> {
    let key = file_key(of.path).ok()?;
    let from_hdr = tone_mapped(&key);
    of.find(&from_hdr).or_else(|| of.find(&key))
}

/// Makes the strip of a video. This takes seconds, and minutes for long footage. One of the same
/// version of the file is kept.
pub fn make_filmstrip(
    tools: &Tools,
    of: &StripOf,
    cancel: &Cancel,
) -> Result<Filmstrip, MediaError> {
    let transfer = hdr_transfer(tools, MediaKind::Video, of.path, of.colour);
    let mut key = file_key(of.path)?;
    if transfer.is_some() {
        key = tone_mapped(&key);
    }
    if let Some(found) = of.find(&key) {
        return Ok(found);
    }
    let picture = of.cached(&key, "jpg");
    let temporary = picture.temporary()?;
    let made = draw(tools, of, transfer.as_deref(), &temporary, cancel).and_then(|()| {
        let layout = jpeg_size(&temporary)
            .and_then(|size| Grid::of(of.seconds).layout(size, of.seconds))
            .ok_or_else(|| MediaError::unreadable("its strip came out wrong"))?;
        keep_layout(&of.cached(&key, "json"), &layout)?;
        picture.publish(&temporary)?;
        Ok(layout)
    });
    if made.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    Ok(Filmstrip {
        picture: picture.path(),
        layout: made?,
    })
}

fn keep_layout(cached: &Cached, layout: &StripLayout) -> io::Result<()> {
    let temporary = cached.temporary()?;
    let text = serde_json::to_vec(layout).map_err(io::Error::other)?;
    fs::write(&temporary, text)?;
    cached.publish(&temporary)
}

struct Reading {
    with_hardware: bool,
    only_keyframes: bool,
}

impl Reading {
    /// The fastest first. ffmpeg draws nothing of footage with a single keyframe when it reads no others.
    fn ways(is_heavy: bool) -> impl Iterator<Item = Self> {
        let ways = [(true, true), (false, true), (true, false), (false, false)];
        ways.into_iter()
            .filter(move |(_, only_keyframes)| is_heavy || !only_keyframes)
            .filter(|(with_hardware, _)| cfg!(target_os = "macos") || !with_hardware)
            .map(|(with_hardware, only_keyframes)| Self {
                with_hardware,
                only_keyframes,
            })
    }
}

fn draw(
    tools: &Tools,
    of: &StripOf,
    hdr_transfer: Option<&str>,
    to: &Path,
    cancel: &Cancel,
) -> Result<(), MediaError> {
    let grid = Grid::of(of.seconds);
    let mut filters = vec![
        format!("fps=1/{}", grid.interval),
        // The last picture may start long before the end, above all when only keyframes are read.
        format!("tpad=stop_mode=clone:stop={}", COLUMNS * grid.rows),
        format!("scale=-2:{TILE_HEIGHT}:flags=bilinear"),
    ];
    if let Some(transfer) = hdr_transfer.filter(|_| can_tone_map(tools)) {
        filters.push(tone_map(transfer));
    }
    filters.push(format!("tile={COLUMNS}x{}", grid.rows));
    let filters = filters.join(",");
    let mut drawn = Err(MediaError::unreadable("no strip could be made of it"));
    for Reading {
        with_hardware,
        only_keyframes,
    } in Reading::ways(is_heavy(tools, of))
    {
        let mut options: Vec<&str> = Vec::new();
        if with_hardware {
            options.extend(["-hwaccel", "videotoolbox"]);
        }
        if only_keyframes {
            options.extend(["-skip_frame", "nokey"]);
        }
        options.extend(["-an", "-sn", "-dn"]);
        let mut command = tools.ffmpeg_reading(Input::new(of.path).with(options))?;
        command
            .args(["-v", "error", "-map", "0:v:0", "-vf", &filters])
            .args([
                "-frames:v",
                "1",
                "-update",
                "1",
                "-q:v",
                "5",
                "-f",
                "image2",
            ])
            .arg(to);
        drawn = run_until(command, cancel);
        if drawn.is_ok() || matches!(drawn, Err(MediaError::Cancelled)) {
            break;
        }
    }
    drawn
}

fn run_until(mut command: Command, cancel: &Cancel) -> Result<(), MediaError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut group = Group::spawn(&mut command)?;
    let deadline = Instant::now() + TIME_LIMIT;
    loop {
        cancel.check()?;
        match group.exit_code()? {
            Some(0) => return Ok(()),
            Some(_) => return Err(MediaError::unreadable("no strip could be made of it")),
            None if Instant::now() > deadline => return Err(MediaError::Stalled("ffmpeg")),
            None => thread::sleep(EXIT_CHECK),
        }
    }
}

/// The keyframes alone of 4K, HEVC and high bitrates are near enough and take a fraction of the time.
fn is_heavy(tools: &Tools, of: &StripOf) -> bool {
    let Ok(probe) = probe_file(tools, of.path) else {
        return false;
    };
    let sides = [probe.width, probe.height].map(Option::unwrap_or_default);
    let bytes = fs::metadata(of.path).map_or(0, |file| file.len());
    sides[0].min(sides[1]) >= 1800
        || sides[0].max(sides[1]) >= 3200
        || probe.video_codec.as_deref() == Some("hevc")
        || bytes as f64 * 8.0 / of.seconds > HEAVY_BITRATE
}

/// Width and height from the start of a frame in a JPEG.
fn jpeg_size(path: &Path) -> Option<(u32, u32)> {
    const HEAD: usize = 64 * 1024;
    let mut bytes = vec![0; HEAD];
    let mut file = fs::File::open(path).ok()?;
    let count = io::Read::read(&mut file, &mut bytes).ok()?;
    let mut rest = bytes[..count].strip_prefix(&[0xff, 0xd8])?;
    loop {
        let [0xff, marker, length @ ..] = rest else {
            return None;
        };
        let length = u16::from_be_bytes([*length.first()?, *length.get(1)?]);
        let is_frame = matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc);
        if is_frame {
            let side = |at: usize| Some(u16::from_be_bytes([*rest.get(at)?, *rest.get(at + 1)?]));
            return Some((side(7)?.into(), side(5)?.into()));
        }
        rest = rest.get(2 + usize::from(length)..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_footage_has_fewer_frames_a_second() {
        let grid = |seconds| {
            let Grid {
                interval,
                count,
                rows,
            } = Grid::of(seconds);
            (interval, count, rows)
        };
        assert_eq!(grid(0.2), (0.5, 1, 1));
        assert_eq!(grid(10.2), (0.5, 21, 3));
        assert_eq!(grid(500.0), (0.5, 1000, 100));
        assert_eq!(grid(501.0), (1.0, 501, 51));
        assert_eq!(grid(7200.0), (7.5, 960, 96));
    }

    #[test]
    fn a_time_has_the_nearest_frame() {
        let layout = Grid::of(10.0).layout((1140, 128), 10.0).unwrap();
        assert_eq!(layout.tile_at(0.2), (0, 0));
        assert_eq!(layout.tile_at(0.3), (114, 0));
        assert_eq!(layout.tile_at(5.0), (0, 64));
        assert_eq!(layout.tile_at(99.0), (9 * 114, 64));
        assert_eq!(layout.tile_at(-1.0), (0, 0));
        assert!(!layout.fits((1140, 64)));
    }
}
