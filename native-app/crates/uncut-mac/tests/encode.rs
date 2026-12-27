//! The Mac's encoders with pictures and sound that don't come in step. The writer takes neither
//! track much further than the other, so a caller must never be held up over one of them.
#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use uncut_engine::Platform;
use uncut_media::test_support::tools;
use uncut_media::{Codec, EncodeSettings, Encoder, FrameSink, Quality, Rate};
use uncut_render::OutputPool;

const LARGE: (u32, u32) = (3840, 2160);
const SMALL: (u32, u32) = (640, 360);
const PICTURES: u64 = 240;
const SAMPLES_A_PICTURE: usize = 800;
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// When the sound comes, in pictures.
#[derive(Clone, Copy, Debug)]
struct Sound {
    /// It is that far ahead of the pictures, or behind when negative.
    ahead: i64,
    /// How much of it there is.
    length: u64,
}

struct Film {
    sink: Box<dyn FrameSink>,
    pool: Box<dyn OutputPool>,
    platform: Platform,
    heard: u64,
}

impl Film {
    fn new(path: &Path, size: (u32, u32), has_sound: bool) -> Self {
        let platform = uncut_mac::platform(tools()).unwrap();
        let settings = EncodeSettings {
            path: path.to_owned(),
            size,
            rate: Rate { num: 60, den: 1 },
            codec: Codec::H264,
            encoder: Encoder::Hardware,
            quality: Quality::Standard,
            bitrate: None,
            alpha: false,
            sound: has_sound,
        };
        let sink = platform.encoders[0].open(&settings).unwrap();
        let pool = (platform.output)(size, sink.layout()).unwrap();
        Self {
            sink,
            pool,
            platform,
            heard: 0,
        }
    }

    fn picture(&mut self, index: u64) {
        let gpu = &self.platform.gpu;
        let planes = self.pool.acquire(gpu).unwrap();
        let drawn = gpu.queue.submit([]);
        let frame = self.pool.finish(gpu, planes, drawn).unwrap();
        self.sink.frame(index, frame).unwrap();
    }

    fn sound_until(&mut self, picture: u64) {
        while self.heard < picture {
            self.sink.sound(&[[0.1; 2]; SAMPLES_A_PICTURE]).unwrap();
            self.heard += 1;
        }
    }
}

fn make(path: &Path, size: (u32, u32), sound: Option<Sound>) {
    let mut film = Film::new(path, size, sound.is_some());
    for picture in 0..PICTURES {
        if let Some(sound) = sound {
            let due = picture.saturating_add_signed(sound.ahead + 1);
            film.sound_until(due.min(sound.length));
        }
        film.picture(picture);
    }
    if let Some(sound) = sound {
        film.sound_until(sound.length);
    }
    film.sink.finish().unwrap();
}

/// How many pictures the file has, and how long its sound is in seconds.
fn look_at(path: &Path) -> (u64, Option<f64>) {
    let entries = "stream=codec_type,nb_frames,duration";
    let tools = tools();
    let ffprobe = tools.ffprobe().unwrap();
    let asked = Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", entries, "-of", "json"])
        .arg(path)
        .output()
        .unwrap();
    let told: serde_json::Value = serde_json::from_slice(&asked.stdout).unwrap();
    let streams = told["streams"].as_array().unwrap();
    let of = |kind: &str| streams.iter().find(|stream| stream["codec_type"] == kind);
    let number = |value: &serde_json::Value| value.as_str().unwrap().parse::<f64>().unwrap();
    let pictures = number(&of("video").unwrap()["nb_frames"]) as u64;
    (
        pictures,
        of("audio").map(|audio| number(&audio["duration"])),
    )
}

fn check(name: &str, size: (u32, u32), sound: Option<Sound>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("film.mp4");
    let (done, is_done) = channel();
    let making = path.clone();
    thread::spawn(move || {
        make(&making, size, sound);
        let _ = done.send(());
    });
    let ended = is_done.recv_timeout(TIME_LIMIT);
    assert!(ended.is_ok(), "{name}: {ended:?}");
    let (pictures, heard) = look_at(&path);
    assert_eq!(pictures, PICTURES, "{name}");
    let length = sound.map(|sound| sound.length.min(PICTURES) as f64 / 60.0);
    let wanted = length.filter(|length| *length > 0.0);
    assert_eq!(wanted.is_some(), heard.is_some(), "{name}");
    let off = wanted.unwrap_or(0.0) - heard.unwrap_or(0.0);
    assert!(off.abs() < 0.03, "{name}: the sound is {heard:?} s");
}

/// The writer's limits are in seconds, and only the largest pictures bring the encoder near them.
#[test]
fn neither_track_has_to_wait_for_the_other() {
    let of = |ahead, length| Some(Sound { ahead, length });
    for (name, size, sound) in [
        ("in step", LARGE, of(0, PICTURES)),
        ("sound two seconds ahead", SMALL, of(120, PICTURES)),
        ("all the sound first", LARGE, of(PICTURES as i64, PICTURES)),
        ("sound two seconds behind", SMALL, of(-120, PICTURES)),
        (
            "all the sound last",
            LARGE,
            of(-(PICTURES as i64) - 1, PICTURES),
        ),
        ("shorter sound", SMALL, of(0, PICTURES / 4)),
        ("longer sound", SMALL, of(0, PICTURES + 90)),
        ("no samples", SMALL, of(0, 0)),
        ("no sound", SMALL, None),
    ] {
        check(name, size, sound);
    }
}
