//! The synthetic media set of `judge/media/make-set.ts`, and measures for what is decoded from it.
//! A missing ffmpeg or Node stops a test: a set that can't be made proves nothing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::tools::Tools;
use crate::{Frame, MediaAddress, MediaFile, MediaTime, PixelLayout, Pixels, Plane};

/// Every frame of the set carries its number in this many cells along its top edge, the lowest
/// bit first.
const NUMBER_BITS: u32 = 16;
const MIDDLE_GREY: f64 = 125.5;
const WINDOW: usize = 8;
const STEP: usize = 4;

/// Of the set, the file that only a tool of macOS can make.
pub fn is_missing(name: &str) -> bool {
    name == "still.heic" && !cfg!(target_os = "macos")
}

pub fn tools() -> Tools {
    Tools::from_environment()
}

/// The folder of the set. Made on first use, and again when the script has changed.
pub fn media_set() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let made = Command::new("node")
            .arg(workspace.join("judge/media/make-set.ts"))
            .output()
            .expect("Node makes the media set");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        let answer = String::from_utf8_lossy(&made.stdout);
        let folder = answer.trim().split(" (").next().unwrap_or_default();
        PathBuf::from(folder)
    })
}

pub fn open(name: &str) -> Arc<MediaFile> {
    let address = MediaAddress::File(media_set().join(name));
    MediaFile::open(&address, &tools()).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Every frame of a video in the order ffmpeg shows them when it decodes the whole file, without
/// any seek: when each starts, and its number.
pub struct Truth {
    pub frames: Vec<(MediaTime, u32)>,
}

impl Truth {
    pub fn of(name: &str) -> Self {
        let output = Command::new(tools().ffmpeg().expect("ffmpeg"))
            .args([
                "-v",
                "info",
                "-nostdin",
                "-nostats",
                "-noautorotate",
                "-copyts",
            ])
            .args(["-threads", "2", "-filter_threads", "2", "-i"])
            .arg(media_set().join(name))
            .args(["-an", "-fps_mode", "passthrough", "-vf"])
            .arg("scale=640:360,format=gray,crop=640:1:0:20,showinfo=checksum=0")
            .args(["-f", "rawvideo", "pipe:1"])
            .output()
            .expect("ffmpeg runs");
        let messages = String::from_utf8_lossy(&output.stderr);
        let origin = messages
            .lines()
            .find_map(|line| line.split_once("start: ")?.1.split(',').next())
            .and_then(|start| start.parse::<f64>().ok())
            .unwrap_or(0.0);
        let is_indexed = open(name).index().is_some();
        let origin = MediaTime::from_seconds(if is_indexed { 0.0 } else { origin.max(0.0) });
        let starts = shown_times(&messages);
        let numbers = output
            .stdout
            .as_chunks::<640>()
            .0
            .iter()
            .map(|row| number_in(row.len(), |x| f64::from(row[x])));
        let frames: Vec<_> = starts
            .into_iter()
            .map(|start| start.minus(origin))
            .zip(numbers)
            .collect();
        assert!(!frames.is_empty(), "{name}: {messages}");
        Self { frames }
    }

    /// The number of the frame to show at a time.
    pub fn number_at(&self, at: MediaTime) -> u32 {
        let limit = at.plus(MediaTime::TOLERANCE);
        let started = self.frames.partition_point(|(start, _)| *start <= limit);
        self.frames[started.saturating_sub(1)].1
    }

    pub fn end(&self) -> MediaTime {
        self.frames[self.frames.len() - 1].0
    }
}

fn shown_times(messages: &str) -> Vec<MediaTime> {
    let mut base = (1, 1);
    let mut times = Vec::new();
    for line in messages.lines() {
        if let Some((_, rest)) = line.split_once("config in time_base: ") {
            let fraction = rest.split(',').next().and_then(|text| text.split_once('/'));
            let (num, den) = fraction.expect("a time base");
            base = (num.parse().expect("a number"), den.parse().expect("one"));
        } else if let Some((_, rest)) = line.split_once(" pts:")
            && line.starts_with("[Parsed_showinfo")
        {
            let ticks = rest.split_whitespace().next().unwrap_or_default();
            let ticks: i64 = ticks.parse().expect("a time");
            times.push(MediaTime::new(ticks * base.0, base.1));
        }
    }
    times
}

fn number_in(width: usize, luma: impl Fn(usize) -> f64) -> u32 {
    let cell = width as f64 / f64::from(NUMBER_BITS);
    (0..NUMBER_BITS)
        .filter(|bit| luma(((f64::from(*bit) + 0.5) * cell) as usize) > MIDDLE_GREY)
        .fold(0, |number, bit| number | 1 << bit)
}

/// The number a frame carries. Its pixels have to be in memory.
pub fn frame_number(frame: &Frame) -> u32 {
    let plane = &planes_of(frame)[0];
    let shape = frame.layout.planes(frame.size)[0];
    let (sample, pixel) = (SampleShape::of(frame.layout), shape.pixel_bytes as usize);
    let row = &plane.bytes[shape.height as usize / 18 * plane.stride..];
    number_in(shape.width as usize, |x| sample.read(&row[x * pixel..]))
}

/// One channel of a picture on a scale of 0 to 255.
pub struct Channel {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f64>,
}

fn planes_of(frame: &Frame) -> &[Plane] {
    match &frame.pixels {
        Pixels::Memory(planes) => planes,
        _ => panic!("the pixels aren't in memory"),
    }
}

/// Every channel of a frame, whatever its layout.
pub fn channels(frame: &Frame) -> Vec<Channel> {
    let planes = planes_of(frame);
    let shapes = frame.layout.planes(frame.size);
    let mut channels = Vec::new();
    for (plane, shape) in planes.iter().zip(shapes) {
        let sample = SampleShape::of(frame.layout);
        let interleaved = shape.pixel_bytes as usize / sample.bytes;
        for channel in 0..interleaved {
            let (width, height) = (shape.width as usize, shape.height as usize);
            let mut values = Vec::with_capacity(width * height);
            for y in 0..height {
                let row = &plane.bytes[y * plane.stride..];
                for x in 0..width {
                    let at = (x * interleaved + channel) * sample.bytes;
                    values.push(sample.read(&row[at..]));
                }
            }
            channels.push(Channel {
                width,
                height,
                values,
            });
        }
    }
    channels
}

struct SampleShape {
    bytes: usize,
    /// What a sample is divided by to land on 0 to 255. Nothing for 16-bit floats from 0 to 1.
    scale: Option<f64>,
}

impl SampleShape {
    fn of(layout: PixelLayout) -> Self {
        let (bytes, scale) = match layout {
            PixelLayout::Nv12 | PixelLayout::I420 | PixelLayout::Rgba8 => (1, Some(1.0)),
            PixelLayout::P010 => (2, Some(256.0)),
            PixelLayout::I420P10 => (2, Some(4.0)),
            PixelLayout::Rgba16Float => (2, None),
        };
        Self { bytes, scale }
    }

    fn read(&self, bytes: &[u8]) -> f64 {
        let wide = || u16::from_le_bytes([bytes[0], bytes[1]]);
        match self.scale {
            None => half(wide()) * 255.0,
            Some(scale) if self.bytes == 1 => f64::from(bytes[0]) / scale,
            Some(scale) => f64::from(wide()) / scale,
        }
    }
}

fn half(bits: u16) -> f64 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let exponent = i32::from(bits >> 10 & 31);
    let fraction = f64::from(bits & 1023) / 1024.0;
    sign * match exponent {
        0 => fraction * 2_f64.powi(-14),
        _ => (1.0 + fraction) * 2_f64.powi(exponent - 15),
    }
}

/// The structural similarity of two channels, as ffmpeg's `ssim` filter measures it: windows of 8
/// by 8 samples, 4 apart.
pub fn ssim(a: &Channel, b: &Channel) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let (mut sum, mut windows) = (0.0, 0.0);
    for y in (0..=a.height.saturating_sub(WINDOW)).step_by(STEP) {
        for x in (0..=a.width.saturating_sub(WINDOW)).step_by(STEP) {
            sum += window_similarity(a, b, x, y);
            windows += 1.0;
        }
    }
    sum / windows
}

fn window_similarity(a: &Channel, b: &Channel, left: usize, top: usize) -> f64 {
    const C1: f64 = 0.01 * 0.01 * 255.0 * 255.0;
    const C2: f64 = 0.03 * 0.03 * 255.0 * 255.0;
    let (mut sum_a, mut sum_b, mut square_a, mut square_b, mut product) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for y in top..top + WINDOW {
        for x in left..left + WINDOW {
            let (a, b) = (a.values[y * a.width + x], b.values[y * b.width + x]);
            sum_a += a;
            sum_b += b;
            square_a += a * a;
            square_b += b * b;
            product += a * b;
        }
    }
    let count = (WINDOW * WINDOW) as f64;
    let (mean_a, mean_b) = (sum_a / count, sum_b / count);
    let spread_a = square_a / count - mean_a * mean_a;
    let spread_b = square_b / count - mean_b * mean_b;
    let shared = product / count - mean_a * mean_b;
    (2.0 * mean_a * mean_b + C1) * (2.0 * shared + C2)
        / ((mean_a * mean_a + mean_b * mean_b + C1) * (spread_a + spread_b + C2))
}

/// Numbers that are the same in every run.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// From 0 up to, but without, `limit`.
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }

    pub fn share(&mut self) -> f64 {
        self.below(1 << 30) as f64 / f64::from(1 << 30)
    }
}

/// Every video of the set that can be read, by name.
pub const VIDEOS: [&str; 27] = [
    "h264-bframes.mp4",
    "h264-open-gop.mp4",
    "h264-one-gop.mp4",
    "h264-mono.mov",
    "h264-surround.mp4",
    "h264-full-range.mp4",
    "h264-23.976.mp4",
    "h264-29.97.mp4",
    "h264-59.94.mp4",
    "hevc-8bit.mp4",
    "hevc-10bit.mov",
    "hevc-hev1.mp4",
    "hevc-layers.mp4",
    "hlg.mp4",
    "pq.mp4",
    "vfr.mp4",
    "prores-hq.mov",
    "prores-4444.mov",
    "av1.mp4",
    "rotated-90.mp4",
    "rotated-180.mp4",
    "rotated-270.mov",
    "trimmed.mp4",
    "late-picture.mp4",
    "late-sound.mp4",
    "fragmented.mp4",
    "container.mkv",
];
/// Those ffmpeg alone can read.
pub const ONLY_FFMPEG: [&str; 5] = [
    "fragmented.mp4",
    "container.mkv",
    "transport.ts",
    "vp9.webm",
    "mirrored.mp4",
];

/// Runs a test that measures milliseconds. When it fails while the Mac was too busy to keep time at
/// all, that says nothing, so it runs again. It never passes without a good run.
pub fn measured(test: fn()) {
    const TRIES: usize = 4;
    for _ in 0..TRIES {
        let watch = TimeKeeper::start();
        let outcome = std::panic::catch_unwind(test);
        let late = watch.worst_delay();
        match outcome {
            Ok(()) => return,
            Err(why) if late < Duration::from_millis(4) => std::panic::resume_unwind(why),
            Err(_) => println!("again, as the Mac was {late:?} late"),
        }
    }
    panic!("the Mac was too busy to measure anything, {TRIES} times");
}

/// Wakes up all the time, and notes how late the worst time was.
struct TimeKeeper {
    is_over: Arc<AtomicBool>,
    work: JoinHandle<Duration>,
}

impl TimeKeeper {
    fn start() -> Self {
        const NAP: Duration = Duration::from_millis(5);
        let is_over = Arc::new(AtomicBool::new(false));
        let ends = Arc::clone(&is_over);
        let work = thread::spawn(move || {
            let mut worst = Duration::ZERO;
            while !ends.load(Ordering::Relaxed) {
                let asked = Instant::now();
                thread::sleep(NAP);
                worst = worst.max(asked.elapsed().saturating_sub(NAP));
            }
            worst
        });
        Self { is_over, work }
    }

    fn worst_delay(self) -> Duration {
        self.is_over.store(true, Ordering::Relaxed);
        self.work.join().unwrap_or_default()
    }
}
