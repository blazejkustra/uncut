//! Copies of footage: the same pictures at the same times, and backwards ones in the other order.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use uncut_media::test_support::{Truth, media_set, open, tools};
use uncut_media::tools::{Hold, Reins, Tools};
use uncut_media::{
    BackwardsCopy, BackwardsSource, Cancel, Colour, CopyFileState, Makers, MediaError, MediaFile,
    MediaTime, SmallCopy, copies_in, file_key, make_backwards_copy, make_small_copy, weigh,
};

/// Half a tick of the clocks of ffmpeg's MP4 files at the rates of the set.
const NEAR: f64 = 0.000_1;

fn reins() -> Reins {
    Reins {
        cancel: Cancel::default(),
        hold: Hold::default(),
        limit: Duration::from_secs(120),
    }
}

fn with_ffmpeg(tools: &Tools) -> Makers<'_> {
    Makers {
        tools,
        drawer: None,
    }
}

fn small_copy_of(path: &Path, project: &Path, reins: &Reins) -> Result<PathBuf, MediaError> {
    let weight = weigh(&tools(), path)?;
    let copy = SmallCopy {
        project,
        media_id: "m",
        path,
        key: &weight.key(path)?,
    };
    make_small_copy(&with_ffmpeg(&tools()), &copy, &weight, reins, &mut |_| {})
}

fn small_copy_in_set(name: &str, project: &Path) -> PathBuf {
    small_copy_of(&media_set().join(name), project, &reins())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn truth_of(copy: &Path) -> Truth {
    Truth::of(copy.to_str().unwrap())
}

fn assert_same_times(name: &str, copy: &[MediaTime], original: &[MediaTime]) {
    assert_eq!(copy.len(), original.len(), "{name}");
    for (index, (copy, original)) in copy.iter().zip(original).enumerate() {
        let apart = (copy.seconds() - original.seconds()).abs();
        assert!(
            apart < NEAR,
            "{name} frame {index}: {copy:?}, not {original:?}"
        );
    }
}

#[test]
fn a_small_copy_shows_every_picture_when_the_original_does() {
    let project = tempfile::tempdir().unwrap();
    for name in [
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
        "transport.ts",
        "container.mkv",
        "vp9.webm",
        "av1.mp4",
    ] {
        let copy = truth_of(&small_copy_in_set(name, project.path()));
        let original = Truth::of(name);
        let split = |truth: &Truth| -> (Vec<_>, Vec<_>) { truth.frames.iter().copied().unzip() };
        let ((copy_times, copy_numbers), (times, numbers)) = (split(&copy), split(&original));
        assert_eq!(copy_numbers, numbers, "{name}");
        assert_same_times(name, &copy_times, &times);
    }
}

#[test]
fn a_small_copy_fits_the_box_and_stands_upright() {
    let project = tempfile::tempdir().unwrap();
    let size = |name| {
        let copy = open(small_copy_in_set(name, project.path()).to_str().unwrap());
        copy.info().unwrap().size
    };
    let (width, height) = open("rotated-90.mp4").info().unwrap().size;
    assert_eq!(size("rotated-90.mp4"), (height, width));
    assert_eq!(size("h264-bframes.mp4"), (width, height));
    let large = project.path().join("large.mov");
    draw(
        &large,
        "testsrc2=s=3840x1600:r=30:d=0.2",
        &["-c:v", "prores_ks"],
    );
    let copy = small_copy_of(&large, project.path(), &reins()).unwrap();
    let copy = open(copy.to_str().unwrap());
    assert_eq!(copy.info().unwrap().size, (1280, 534));
    assert_eq!(copy.info().unwrap().colour.matrix, 1);
}

#[test]
fn copies_of_hdr_are_sdr() {
    let project = tempfile::tempdir().unwrap();
    for name in ["hlg.mp4", "pq.mp4"] {
        let path = media_set().join(name);
        let weight = weigh(&tools(), &path).unwrap();
        assert!(weight.needs_copy);
        assert_ne!(weight.key(&path).unwrap(), file_key(&path).unwrap());
        let copy = open(small_copy_in_set(name, project.path()).to_str().unwrap());
        let sdr = Colour {
            primaries: 1,
            transfer: 1,
            matrix: 1,
            is_full_range: false,
        };
        assert_eq!(copy.info().unwrap().colour, sdr, "{name}");
    }
}

#[test]
fn only_heavy_footage_needs_a_small_copy() {
    let needs = |name| weigh(&tools(), &media_set().join(name)).unwrap().needs_copy;
    for name in ["hevc-8bit.mp4", "hlg.mp4", "vp9.webm", "transport.ts"] {
        assert!(needs(name), "{name}");
    }
    for name in [
        "h264-bframes.mp4",
        "prores-hq.mov",
        "prores-4444.mov",
        "vfr.mp4",
    ] {
        assert!(!needs(name), "{name}");
    }
    for name in ["still.png", "stereo.wav", "empty.mp4"] {
        assert!(weigh(&tools(), &media_set().join(name)).is_err(), "{name}");
    }
}

fn draw(to: &Path, source: &str, options: &[&str]) {
    let drawn = Command::new(tools().ffmpeg().unwrap())
        .args("-v error -nostdin -y -threads 2 -filter_threads 2 -f lavfi -i".split(' '))
        .arg(source)
        .args(["-threads", "2"])
        .args(options)
        .arg(to)
        .status();
    assert!(drawn.unwrap().success());
}

fn long_footage(folder: &Path) -> PathBuf {
    let path = folder.join("long.mp4");
    let options = ["-c:v", "libx264", "-preset", "ultrafast", "-qp", "40"];
    draw(&path, "testsrc2=s=1920x1080:r=60:d=60", &options);
    path
}

fn files_in(folder: &Path) -> usize {
    fs::read_dir(folder).unwrap().count()
}

#[test]
fn a_copy_that_is_cancelled_or_out_of_date_leaves_nothing() {
    let project = tempfile::tempdir().unwrap();
    let path = long_footage(project.path());
    let folder = SmallCopy::folder(project.path());

    let asked = reins();
    let cancel = asked.cancel.clone();
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        cancel.cancel();
    });
    let started = Instant::now();
    let cancelled = small_copy_of(&path, project.path(), &asked);
    assert_eq!(cancelled, Err(MediaError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(2));
    later.join().unwrap();
    assert_eq!(files_in(&folder), 0);

    let short = project.path().join("short.mp4");
    fs::copy(media_set().join("hevc-8bit.mp4"), &short).unwrap();
    let weight = weigh(&tools(), &short).unwrap();
    let copy = SmallCopy {
        project: project.path(),
        media_id: "m",
        path: &short,
        key: "000000000000",
    };
    let outdated = make_small_copy(
        &with_ffmpeg(&tools()),
        &copy,
        &weight,
        &reins(),
        &mut |_| {},
    );
    assert!(matches!(outdated, Err(MediaError::Unreadable(_))));
    assert_eq!(files_in(&folder), 0);
}

#[test]
fn a_file_under_its_temporary_name_is_no_copy_until_it_is_whole() {
    let project = tempfile::tempdir().unwrap();
    let path = long_footage(project.path());
    let weight = weigh(&tools(), &path).unwrap();
    let key = weight.key(&path).unwrap();
    let copy = SmallCopy {
        project: project.path(),
        media_id: "m",
        path: &path,
        key: &key,
    };
    let mut told = Vec::new();
    let mut look = |share: f64| {
        assert_eq!(copy.find(), None);
        let files = copies_in(project.path(), &SmallCopy::folder(project.path()));
        assert_eq!(files[0].state, CopyFileState::BeingMade);
        assert_eq!(files[0].name, copy.name());
        told.push(share);
    };
    let made =
        make_small_copy(&with_ffmpeg(&tools()), &copy, &weight, &reins(), &mut look).unwrap();
    assert!(told.is_sorted() && told.len() > 2, "{told:?}");
    assert_eq!(copy.find().unwrap(), fs::canonicalize(made).unwrap());
}

fn backwards(name: &str, project: &Path, from: u64, to: u64) -> BackwardsCopy {
    let path = media_set().join(name);
    let file: std::sync::Arc<MediaFile> = open(name);
    let info = file.info().unwrap();
    BackwardsCopy {
        project: project.to_path_buf(),
        media_id: "m".into(),
        key: file_key(&path).unwrap(),
        path,
        from,
        to,
        fps: 30.0,
        source: BackwardsSource {
            size: Some(info.size),
            fps: file.probe().fps_value,
            has_sound: file.probe().has_audio,
        },
    }
}

#[test]
fn a_backwards_copy_shows_the_pictures_of_its_range_last_first() {
    let project = tempfile::tempdir().unwrap();
    let source = |file: BackwardsSource| BackwardsSource {
        // As if the pictures were so large that a piece holds eleven frames.
        size: Some((3840, 1452)),
        ..file
    };
    for name in [
        "h264-bframes.mp4",
        "h264-one-gop.mp4",
        "h264-open-gop.mp4",
        "hevc-10bit.mov",
        "hlg.mp4",
        "prores-hq.mov",
        "container.mkv",
    ] {
        let (from, to) = if name == "prores-hq.mov" {
            (2, 57)
        } else {
            (20, 75)
        };
        let mut copy = backwards(name, project.path(), from, to);
        copy.source = source(copy.source);
        let mut steps = Vec::new();
        let mut on_step = |done, all| steps.push((done, all));
        let made = make_backwards_copy(&tools(), &copy, &reins(), &mut on_step).unwrap();
        let all = steps.len();
        assert!(all > 5, "{name}: {steps:?}");
        assert_eq!(steps, (1..=all).map(|done| (done, all)).collect::<Vec<_>>());

        let (times, numbers): (Vec<_>, Vec<_>) = truth_of(&made).frames.into_iter().unzip();
        let forwards: Vec<_> = Truth::of(name).frames[from as usize..to as usize]
            .iter()
            .map(|f| f.1)
            .collect();
        assert_eq!(
            numbers,
            forwards.into_iter().rev().collect::<Vec<_>>(),
            "{name}"
        );
        let even: Vec<_> = (0..55).map(|n| MediaTime::new(n, 30)).collect();
        assert_same_times(name, &times, &even);
        assert_eq!(
            files_in(&BackwardsCopy::folder(project.path())),
            1,
            "{name}"
        );
        fs::remove_file(made).unwrap();
    }
}

fn samples_of(path: &Path, filter: &str) -> Vec<f32> {
    let output = Command::new(tools().ffmpeg().unwrap())
        .args(["-v", "error", "-nostdin", "-threads", "2", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "8000", "-af", filter])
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
fn the_sound_of_a_backwards_copy_is_backwards_and_joined_without_a_gap() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("sweep.mp4");
    let sweep = "aevalsrc='0.4*sin(2*PI*(200*t+120*t*t))':s=48000:d=4";
    let options = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=320x180:r=30:d=4",
        "-c:v",
        "libx264",
    ];
    draw(&path, sweep, &options);
    let mut copy = backwards("h264-bframes.mp4", project.path(), 15, 105);
    copy.key = file_key(&path).unwrap();
    copy.path = path.clone();
    copy.source.size = Some((3840, 2160));
    let made = make_backwards_copy(&tools(), &copy, &reins(), &mut |_, _| {}).unwrap();
    let turned = samples_of(&made, "anull");
    let expected = samples_of(&path, "atrim=start=0.5:end=3.5,areverse");
    assert!(turned.len().abs_diff(expected.len()) < 400);
    let same = likeness(&turned[200..23_000], &expected[200..23_000]);
    assert!(same > 0.99, "{same}");
}

#[test]
fn a_backwards_copy_stays_in_the_project() {
    let [project, elsewhere] = [(), ()].map(|()| tempfile::tempdir().unwrap());
    std::os::unix::fs::symlink(elsewhere.path(), project.path().join(".cache")).unwrap();
    let copy = backwards("h264-bframes.mp4", project.path(), 0, 10);
    let made = make_backwards_copy(&tools(), &copy, &reins(), &mut |_, _| {});
    assert!(
        made.unwrap_err()
            .to_string()
            .contains("leads out of the project")
    );
    assert_eq!(files_in(elsewhere.path()), 0);
}

#[test]
fn a_backwards_copy_that_stops_leaves_nothing() {
    let project = tempfile::tempdir().unwrap();
    let copy = backwards("h264-bframes.mp4", project.path(), 0, 120);
    let asked = reins();
    let stopped = make_backwards_copy(&tools(), &copy, &asked, &mut |_, _| asked.cancel.cancel());
    assert_eq!(stopped, Err(MediaError::Cancelled));
    let outdated = BackwardsCopy {
        key: "000000000000".into(),
        to: 10,
        ..copy.clone()
    };
    let failed = make_backwards_copy(&tools(), &outdated, &reins(), &mut |_, _| {});
    let changed = "The footage changed while it was being reversed.";
    assert_eq!(failed, Err(MediaError::Unreadable(changed.into())));
    let missing = BackwardsCopy {
        path: project.path().join("none.mp4"),
        ..copy
    };
    let failed = make_backwards_copy(&tools(), &missing, &reins(), &mut |_, _| {});
    let Err(MediaError::Encoder(why)) = failed else {
        panic!("{failed:?}");
    };
    assert_eq!(why, "ffmpeg stopped before it was done");
    assert_eq!(files_in(&BackwardsCopy::folder(project.path())), 0);
}
