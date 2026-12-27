//! Small copies whose pictures the worker of the server draws on the GPU: the same pictures at the
//! same times as in the footage, with its sound.
#![cfg(target_os = "macos")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use uncut_media::test_support::{Truth, media_set, open, tools};
use uncut_media::tools::{Hold, Reins};
use uncut_media::{Cancel, Colour, Drawer, Makers, MediaError, SmallCopy, make_small_copy, weigh};

/// Half a tick of the clocks of ffmpeg's MP4 files at the rates of the set.
const NEAR: f64 = 0.000_1;
const ARGUMENT: &str = "copy-worker";

/// The worker behind a script that notes how it ended.
struct Watched {
    folder: tempfile::TempDir,
    drawer: Drawer,
}

impl Watched {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("drawer");
        let (worker, notes) = (
            env!("CARGO_BIN_EXE_uncut-server"),
            folder.path().join("notes"),
        );
        let script = format!(
            "#!/bin/sh\n'{worker}' \"$@\"\nended=$?\necho $ended >> '{}'\nexit $ended\n",
            notes.display()
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            folder,
            drawer: Drawer {
                program,
                argument: ARGUMENT,
            },
        }
    }

    fn project(&self) -> &Path {
        self.folder.path()
    }

    fn copies(&self) -> usize {
        let folder = SmallCopy::folder(self.project());
        fs::read_dir(folder).map_or(0, Iterator::count)
    }

    /// How the worker ended each time.
    fn ends(&self) -> Vec<String> {
        let notes = fs::read_to_string(self.project().join("notes"));
        notes
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn make(
        &self,
        path: &Path,
        reins: &Reins,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<PathBuf, MediaError> {
        let tools = tools();
        let weight = weigh(&tools, path)?;
        let copy = SmallCopy {
            project: self.project(),
            media_id: "m",
            path,
            key: &weight.key(path)?,
        };
        let makers = Makers {
            tools: &tools,
            drawer: Some(&self.drawer),
        };
        make_small_copy(&makers, &copy, &weight, reins, on_progress)
    }

    fn make_of_set(&self, name: &str) -> PathBuf {
        self.make(&media_set().join(name), &reins(), &mut |_| {})
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }
}

fn reins() -> Reins {
    Reins {
        cancel: Cancel::default(),
        hold: Hold::default(),
        limit: Duration::from_secs(120),
    }
}

#[test]
fn every_picture_shows_when_that_of_the_footage_does() {
    let watched = Watched::new();
    let names = [
        "h264-bframes.mp4",
        "h264-open-gop.mp4",
        "h264-one-gop.mp4",
        "h264-23.976.mp4",
        "h264-59.94.mp4",
        "hevc-8bit.mp4",
        "hevc-10bit.mov",
        "hlg.mp4",
        "pq.mp4",
        "prores-hq.mov",
        "vfr.mp4",
        "trimmed.mp4",
        "late-picture.mp4",
        "late-sound.mp4",
        "fragmented.mp4",
        "rotated-90.mp4",
    ];
    for name in names {
        let copy = Truth::of(watched.make_of_set(name).to_str().unwrap());
        let original = Truth::of(name);
        assert_eq!(copy.frames.len(), original.frames.len(), "{name}");
        for ((at, number), (due, wanted)) in copy.frames.iter().zip(&original.frames) {
            let is_readable = name != "rotated-90.mp4";
            assert!(
                number == wanted || !is_readable,
                "{name} at {due:?}: {number}"
            );
            let apart = (at.seconds() - due.seconds()).abs();
            assert!(apart < NEAR, "{name}: {at:?}, not {due:?}");
        }
    }
    let is_drawn = |name| open(name).index().is_some();
    let ends = names.map(|name| if is_drawn(name) { "0" } else { "1" });
    assert_eq!(watched.ends(), ends);
    assert!(ends.iter().filter(|end| **end == "0").count() > 12);
}

#[test]
fn a_copy_stands_upright_in_colours_everybody_knows() {
    let watched = Watched::new();
    let info = |name: &str| open(name).info().unwrap().clone();
    let (width, height) = info("rotated-90.mp4").size;
    let sdr = Colour {
        primaries: 1,
        transfer: 1,
        matrix: 1,
        is_full_range: false,
    };
    for (name, size) in [
        ("rotated-90.mp4", (height, width)),
        ("hlg.mp4", info("hlg.mp4").size),
        ("h264-full-range.mp4", info("h264-full-range.mp4").size),
    ] {
        let copy = open(watched.make_of_set(name).to_str().unwrap());
        let info = copy.info().unwrap();
        assert_eq!((info.size, info.colour), (size, sdr), "{name}");
        assert_eq!(copy.probe().video_codec.as_deref(), Some("h264"));
    }
}

/// From the beginning of the file on, also when the sound begins later.
fn samples_of(path: &Path) -> Vec<f32> {
    let output = Command::new(tools().ffmpeg().unwrap())
        .args(["-v", "error", "-nostdin", "-threads", "2", "-i"])
        .arg(path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-af",
            "aresample=8000:async=1:first_pts=0",
        ])
        .args(["-f", "f32le", "pipe:1"])
        .output()
        .unwrap();
    let samples = output.stdout.as_chunks::<4>().0.iter();
    samples.map(|bytes| f32::from_le_bytes(*bytes)).collect()
}

/// How alike two sounds are, 1 for the same one at any volume.
fn likeness(a: &[f32], b: &[f32]) -> f64 {
    let product = |a: &[f32], b: &[f32]| -> f64 {
        let both = a.iter().zip(b);
        both.map(|(a, b)| f64::from(*a) * f64::from(*b)).sum()
    };
    product(a, b) / (product(a, a) * product(b, b)).sqrt()
}

#[test]
fn the_sound_stays_where_it_is() {
    let watched = Watched::new();
    for name in [
        "h264-bframes.mp4",
        "late-picture.mp4",
        "late-sound.mp4",
        "trimmed.mp4",
    ] {
        let original = samples_of(&media_set().join(name));
        let copy = samples_of(&watched.make_of_set(name));
        let length = original.len().min(copy.len());
        assert!(
            length > 8000 && original.len().abs_diff(copy.len()) < 800,
            "{name}"
        );
        let same = likeness(&original[..length], &copy[..length]);
        assert!(same > 0.95, "{name}: {same}");
    }
}

/// A minute of large pictures.
fn long_footage(folder: &Path) -> PathBuf {
    let path = folder.join("long.mp4");
    let drawn = Command::new(tools().ffmpeg().unwrap())
        .args("-v error -nostdin -y -threads 2 -filter_threads 2 -f lavfi".split(' '))
        .args(["-i", "testsrc2=s=1920x1080:r=60:d=60"])
        .args("-c:v libx264 -preset ultrafast -qp 40 -threads 2".split(' '))
        .arg(&path)
        .status();
    assert!(drawn.unwrap().success());
    path
}

#[test]
fn a_copy_waits_and_stops_when_it_is_told() {
    let watched = Watched::new();
    let path = long_footage(watched.project());
    let asked = reins();
    let (cancel, hold) = (asked.cancel.clone(), asked.hold.clone());
    let (tell, told) = std::sync::mpsc::channel();
    thread::scope(|scope| {
        let making = scope.spawn(|| {
            watched.make(&path, &asked, &mut |share| {
                let _ = tell.send(share);
            })
        });
        let patience = Duration::from_secs(20);
        let first = told.recv_timeout(patience).unwrap();
        hold.set(true);
        thread::sleep(Duration::from_millis(300));
        let held = told.try_iter().last().unwrap_or(first);
        assert_eq!(told.recv_timeout(Duration::from_millis(500)).ok(), None);
        hold.set(false);
        assert!(told.recv_timeout(patience).unwrap() >= held);
        let since = Instant::now();
        cancel.cancel();
        assert_eq!(making.join().unwrap(), Err(MediaError::Cancelled));
        assert!(since.elapsed() < Duration::from_secs(2));
    });
    assert_eq!(watched.copies(), 0);
}

#[test]
fn ffmpeg_makes_the_copy_when_the_gpu_cant() {
    let watched = Watched::new();
    let copy = watched.make_of_set("transport.ts");
    assert_eq!(watched.ends(), ["1"]);
    let copy = Truth::of(copy.to_str().unwrap());
    assert_eq!(copy.frames.len(), Truth::of("transport.ts").frames.len());
    assert_eq!(watched.copies(), 1);
}

#[test]
fn the_worker_tells_who_it_is_for() {
    let output = Command::new(env!("CARGO_BIN_EXE_uncut-server"))
        .arg(ARGUMENT)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let words = String::from_utf8(output.stderr).unwrap();
    assert!(words.contains("is for Uncut itself"), "{words}");
}
