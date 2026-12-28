//! Takes of drawn devices, which all flash and beep at each full second of the same clock.
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{env, fs};

use uncut_mac::capture::{DrawnAccess, DrawnMac, drawn_recorder};
use uncut_media::capture::{
    CaptureProblem, Input, Part, Recorded, Recorder, Right, Take, TakePlan, Waits,
};
use uncut_media::probe::probe_file;
use uncut_media::test_support::{measured, tools};

const FPS: f64 = 30.0;
const CHILD: &str = "UNCUT_TAKE_IN";

fn seconds(seconds: f64) {
    sleep(Duration::from_secs_f64(seconds));
}

fn everything(folder: &Path) -> TakePlan {
    let inputs = [
        (Input::Screen("screen:1".into()), "screen.mp4"),
        (Input::Camera("drawn".into(), 720), "camera.mp4"),
        (Input::Microphone("drawn".into()), "mic.m4a"),
        (Input::System, "system.m4a"),
    ];
    TakePlan {
        fps: FPS,
        inputs: inputs
            .map(|(input, name)| (input, folder.join(name)))
            .into(),
        left_out: Vec::new(),
    }
}

fn allowed() -> Arc<dyn Recorder> {
    drawn_recorder(DrawnMac::default())
}

fn begun(recorder: &dyn Recorder, folder: &Path) -> Box<dyn Take> {
    let mut take = recorder
        .prepare(&everything(folder), &Waits::default())
        .unwrap();
    take.begin();
    take
}

fn decoded(arguments: &[&str], file: &Path) -> Vec<u8> {
    let made = Command::new(tools().ffmpeg().unwrap())
        .args(["-v", "error", "-threads", "2", "-i"])
        .arg(file)
        .args(["-threads", "2", "-filter_threads", "2"])
        .args(arguments)
        .arg("-")
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    made.stdout
}

/// The seconds at which something above `most` begins.
fn beginnings(values: impl Iterator<Item = f32>, most: f32, rate: f64, rests: usize) -> Vec<f64> {
    let mut found = Vec::new();
    let mut quiet = 0;
    for (index, value) in values.enumerate() {
        if value.abs() > most {
            if quiet >= rests {
                found.push(index as f64 / rate);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    found
}

fn flashes(file: &Path) -> Vec<f64> {
    let filter = "scale=8:8:flags=area,format=gray";
    let pictures = decoded(&["-vf", filter, "-f", "rawvideo"], file);
    let brightness = pictures
        .chunks(64)
        .map(|picture| picture.iter().map(|&pixel| f32::from(pixel)).sum::<f32>() / 64.0);
    beginnings(brightness, 215.0, FPS, 1)
}

fn beeps(file: &Path) -> Vec<f64> {
    let sound = decoded(&["-ac", "1", "-ar", "48000", "-f", "f32le"], file);
    let samples = sound
        .as_chunks::<4>()
        .0
        .iter()
        .map(|it| f32::from_le_bytes(*it));
    beginnings(samples, 0.2, 48_000.0, 4800)
}

fn file(recorded: &Recorded, part: Part) -> PathBuf {
    let of = recorded.parts.iter().find(|it| it.part == part);
    of.unwrap().path.clone()
}

/// Each flash with its beep, in milliseconds. One that the start or the pause cut in two may have
/// lost its beep.
fn apart(flashes: &[f64], beeps: &[f64]) -> Vec<f64> {
    let nearest = |flash: &f64| {
        let apart = beeps.iter().map(|beep| (flash - beep) * 1000.0);
        let nearest = apart.min_by(|a, b| a.abs().total_cmp(&b.abs()));
        nearest.filter(|apart| apart.abs() < 500.0)
    };
    flashes.iter().filter_map(nearest).collect()
}

#[test]
fn pictures_and_sounds_of_a_take_with_a_pause_stay_together() {
    measured(flashes_and_beeps_are_together);
}

fn flashes_and_beeps_are_together() {
    let folder = tempfile::tempdir().unwrap();
    let mut take = begun(&*allowed(), folder.path());
    seconds(2.6);
    take.pause();
    seconds(1.35);
    take.resume();
    seconds(2.4);
    let recorded = take.finish().unwrap();
    assert!(
        (4.7..5.3).contains(&recorded.seconds),
        "{}",
        recorded.seconds
    );
    assert_eq!(recorded.parts.len(), 4);
    for part in &recorded.parts {
        let probe = probe_file(&tools(), &part.path).unwrap();
        let apart = (probe.duration_seconds.unwrap() - recorded.seconds).abs();
        assert!(
            apart < 1.0 / FPS,
            "{part:?} is {:?} s",
            probe.duration_seconds
        );
    }
    let screen = flashes(&file(&recorded, Part::Screen));
    let camera = flashes(&file(&recorded, Part::Camera));
    let voice = beeps(&file(&recorded, Part::Microphone));
    let system = beeps(&file(&recorded, Part::System));
    assert!(screen.len() >= 4, "{screen:?}");
    for (name, seen, heard) in [
        ("screen and voice", &screen, &voice),
        ("camera and voice", &camera, &voice),
        ("screen and system", &screen, &system),
    ] {
        let apart = apart(seen, heard);
        println!("{name}: {apart:.1?} ms");
        assert!(apart.len() >= 4 && apart.len() + 2 >= seen.len(), "{name}");
        // A camera sees a flash up to a frame late, and its frame moves by half of one at most.
        let frame = 1000.0 / FPS;
        assert!(
            apart.iter().all(|it| it.abs() <= 1.5 * frame),
            "{name}: {apart:.1?}"
        );
        let usual = apart.iter().sum::<f64>() / apart.len() as f64;
        assert!(usual.abs() <= frame, "{name}: {apart:.1?}");
    }
}

#[test]
fn a_take_that_was_killed_can_be_played_nearly_to_its_end() {
    if let Some(folder) = env::var_os(CHILD) {
        let _take = begun(&*allowed(), Path::new(&folder));
        seconds(60.0);
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["a_take_that_was_killed", "--test-threads=1"])
        .env(CHILD, folder.path())
        .spawn()
        .unwrap();
    let first = folder.path().join("screen.mp4");
    let start = Instant::now();
    while !first.exists() && start.elapsed() < Duration::from_secs(20) {
        seconds(0.05);
    }
    seconds(6.0);
    child.kill().unwrap();
    child.wait().unwrap();
    for name in ["screen.mp4", "camera.mp4", "mic.m4a", "system.m4a"] {
        let probe = probe_file(&tools(), &folder.path().join(name)).unwrap();
        assert!(
            probe.duration_seconds.unwrap() > 2.5,
            "{name} has {:?} s",
            probe.duration_seconds
        );
    }
    assert!(flashes(&first).len() >= 2);
}

#[test]
fn a_window_that_closes_ends_the_take_and_keeps_it() {
    let folder = tempfile::tempdir().unwrap();
    let closed = folder.path().join("closed");
    let recorder = drawn_recorder(DrawnMac {
        closed: Some(closed.clone()),
        ..DrawnMac::default()
    });
    let take = begun(&*recorder, folder.path());
    assert_eq!(take.problem(), None);
    seconds(1.6);
    fs::write(closed, "").unwrap();
    let start = Instant::now();
    while take.problem().is_none() && start.elapsed() < Duration::from_secs(3) {
        seconds(0.02);
    }
    assert!(matches!(take.problem(), Some(CaptureProblem::Gone(_))));
    let recorded = take.finish().unwrap();
    assert_eq!(recorded.parts.len(), 4);
    assert!(recorded.seconds > 1.4);
}

#[test]
fn the_display_stays_on_while_a_take_runs() {
    let folder = tempfile::tempdir().unwrap();
    let keeps_display_on = || {
        let mut pmset = Command::new("pmset");
        let listed = pmset.args(["-g", "assertions"]).output().unwrap().stdout;
        let ours = format!("pid {}(", std::process::id());
        String::from_utf8_lossy(&listed).lines().any(|line| {
            line.contains(&ours)
                && line.contains("PreventUserIdleDisplaySleep")
                && line.contains("Uncut is recording")
        })
    };
    let take = begun(&*allowed(), folder.path());
    assert!(keeps_display_on());
    drop(take);
}

#[test]
fn a_device_that_sends_nothing_is_named_and_the_wait_can_be_given_up() {
    let folder = tempfile::tempdir().unwrap();
    let recorder = drawn_recorder(DrawnMac {
        silent: vec![Part::Microphone],
        ..DrawnMac::default()
    });
    let waits = Waits::default();
    let watched = waits.clone();
    let plan = everything(folder.path());
    let preparing = std::thread::spawn(move || recorder.prepare(&plan, &waits).err());
    let start = Instant::now();
    while watched.part() != Some(Part::Microphone) && start.elapsed() < Duration::from_secs(5) {
        seconds(0.02);
    }
    seconds(0.3);
    assert_eq!(watched.part(), Some(Part::Microphone));
    watched.give_up();
    let problem = preparing.join().unwrap();
    assert_eq!(problem, Some(CaptureProblem::Silent(Part::Microphone)));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn a_sound_of_the_mac_that_never_came_is_told_and_not_kept_as_silence() {
    let folder = tempfile::tempdir().unwrap();
    let recorder = drawn_recorder(DrawnMac {
        silent: vec![Part::System],
        ..DrawnMac::default()
    });
    let take = begun(&*recorder, folder.path());
    seconds(1.2);
    let recorded = take.finish().unwrap();
    let parts: Vec<_> = recorded.parts.iter().map(|it| it.part).collect();
    assert_eq!(parts, [Part::Screen, Part::Camera, Part::Microphone]);
    assert_eq!(recorded.lost, [CaptureProblem::Silent(Part::System)]);
}

#[test]
fn a_take_that_is_cancelled_or_not_allowed_leaves_no_files() {
    let folder = tempfile::tempdir().unwrap();
    let take = begun(&*allowed(), folder.path());
    seconds(0.5);
    drop(take);
    let refused = drawn_recorder(DrawnMac {
        access: DrawnAccess::Refused,
        ..DrawnMac::default()
    });
    let problem = refused
        .prepare(&everything(folder.path()), &Waits::default())
        .err();
    assert_eq!(problem, Some(CaptureProblem::NotAllowed(Right::Screen)));
    let left = fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(left, 0);
}
