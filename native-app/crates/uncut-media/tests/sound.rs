//! Sound, waveforms and posters from real files.

use std::path::Path;
use std::process::Command;

use uncut_media::test_support::{Random, is_missing, media_set, open, tools};
use uncut_media::{
    Cancel, MediaKind, Poster, SoundShelf, SoundSource, Waveform, make_poster, make_waveform,
    peaks, waveform_json,
};

/// Everything ffmpeg decodes from the beginning, as interleaved floats.
fn whole(name: &str, options: &[&str]) -> Vec<f32> {
    let output = Command::new(tools().ffmpeg().unwrap())
        .args(["-v", "error", "-nostdin", "-threads", "2", "-i"])
        .arg(media_set().join(name))
        .args(["-map", "0:a:0", "-vn"])
        .args(options)
        .args(["-f", "f32le", "pipe:1"])
        .output()
        .unwrap();
    let (samples, _) = output.stdout.as_chunks();
    samples
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

fn sound(name: &str) -> Box<dyn SoundSource> {
    open(name).sound().unwrap().unwrap()
}

fn read_all(sound: &mut dyn SoundSource) -> Vec<f32> {
    let channels = usize::from(sound.info().channels);
    let mut all = Vec::new();
    let mut piece = vec![0.0; 4801 * channels];
    loop {
        let count = sound
            .read((all.len() / channels) as u64, &mut piece)
            .unwrap();
        if count == 0 {
            return all;
        }
        all.extend(&piece[..count * channels]);
    }
}

fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
    let pairs = a.iter().zip(b);
    pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

const SOUNDS: [(&str, u16); 11] = [
    ("stereo.m4a", 2),
    ("mono.mp3", 1),
    ("stereo.wav", 2),
    ("surround.flac", 6),
    ("stereo.opus", 2),
    ("sound-only.mov", 2),
    ("h264-bframes.mp4", 2),
    ("h264-mono.mov", 1),
    ("h264-surround.mp4", 6),
    ("vp9.webm", 2),
    ("late-picture.mp4", 2),
];

#[test]
fn reading_on_gives_what_ffmpeg_decodes() {
    for (name, channels) in SOUNDS {
        let mut sound = sound(name);
        let info = sound.info();
        assert_eq!((info.rate, info.channels), (48_000, channels), "{name}");
        let (ours, theirs) = (read_all(&mut *sound), whole(name, &[]));
        let frame = 1024 * usize::from(channels);
        assert!(ours.len().abs_diff(theirs.len()) <= frame, "{name}");
        assert!(largest_difference(&ours, &theirs) < 1e-6, "{name}");
        let length = ours.len() as f64 / f64::from(channels);
        assert!(
            (info.samples as f64 - length).abs() < 2048.0,
            "{name}: {info:?} {length}"
        );
    }
}

/// Matroska writes times in whole milliseconds, so a jump may be off by one.
const WEBM_SLACK: usize = 48;

#[test]
fn any_jump_lands_on_the_exact_sample() {
    let mut random = Random::new(3);
    for (name, channels) in SOUNDS {
        let channels = usize::from(channels);
        let mut sound = sound(name);
        let all = read_all(&mut *sound);
        for _ in 0..8 {
            let at = random.below(all.len() / channels - 600);
            let mut piece = vec![0.0; 500 * channels];
            assert_eq!(sound.read(at as u64, &mut piece).unwrap(), 500, "{name}");
            let mut shifts = 0..=if name == "vp9.webm" { WEBM_SLACK } else { 0 };
            let is_there = shifts.any(|shift| {
                let expected = &all[(at.max(shift) - shift) * channels..][..piece.len()];
                largest_difference(&piece, expected) < 1e-3
            });
            assert!(is_there, "{name} at {at}");
        }
        let past = sound.read(1 << 40, &mut vec![0.0; 100 * channels]);
        assert_eq!(past.unwrap(), 0, "{name}");
    }
}

#[test]
fn a_track_that_begins_late_begins_with_silence() {
    let late = read_all(&mut *sound("late-sound.mp4"));
    let plain = read_all(&mut *sound("h264-bframes.mp4"));
    let shift = 48_000;
    assert!(
        late[..shift - 4096]
            .iter()
            .all(|sample| sample.abs() < 1e-3)
    );
    assert!(largest_difference(&late[shift..], &plain) < 1e-3);
}

#[test]
fn files_without_sound_say_so() {
    for name in ["h264-open-gop.mp4", "still.png"] {
        assert!(open(name).sound().unwrap().is_none(), "{name}");
    }
    let waveform =
        |name: &str| make_waveform(&tools(), &media_set().join(name), &Cancel::default());
    assert_eq!(waveform("h264-open-gop.mp4").unwrap(), Waveform::Silent);
    assert!(waveform("text.mp4").is_err());
}

#[test]
fn the_peaks_of_a_media_follow_its_tone() {
    let mut sound = sound("stereo.wav");
    let peaks = peaks(&mut *sound, 100.0, &Cancel::default()).unwrap();
    assert_eq!(peaks.values.len(), 300);
    assert!(
        peaks.values[..59]
            .iter()
            .all(|peak| (95..=103).contains(peak))
    );
    assert!(peaks.values[61..99].iter().all(|peak| *peak == 0));
}

#[test]
fn a_waveform_file_is_made_once_for_each_version() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("talk.wav");
    std::fs::copy(media_set().join("stereo.wav"), &path).unwrap();
    let make = || {
        waveform_json(
            &tools(),
            project.path(),
            "m-talk",
            &path,
            &Cancel::default(),
        )
        .unwrap()
        .unwrap()
    };
    let first = make();
    let folder = project.path().join(".cache/waveforms");
    let files = || std::fs::read_dir(&folder).unwrap().count();
    let kept = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap();
    std::fs::write(kept.path(), "kept").unwrap();
    assert_eq!(make(), b"kept");
    std::fs::copy(media_set().join("mono.mp3"), &path).unwrap();
    assert_ne!(make(), first);
    assert_eq!(files(), 1);
}

#[test]
fn posters_are_made_for_pictures_only() {
    let project = tempfile::tempdir().unwrap();
    let make = |name: &str, kind, id: &str| {
        let seconds = if name == "prores-4444.mov" { 1.0 } else { 8.0 };
        let poster = Poster {
            project: project.path(),
            media_id: id,
            path: &media_set().join(name),
            kind,
            seconds: Some(seconds),
            colour: None,
        };
        make_poster(&tools(), &poster)
    };
    let is_jpeg = |path: &Path| std::fs::read(path).unwrap().starts_with(&[0xFF, 0xD8]);
    for (name, kind) in [
        ("h264-bframes.mp4", MediaKind::Video),
        ("hlg.mp4", MediaKind::Video),
        ("prores-4444.mov", MediaKind::Video),
        ("still.png", MediaKind::Image),
        ("shot%d.png", MediaKind::Image),
        ("still.heic", MediaKind::Image),
        ("moving.gif", MediaKind::Image),
    ] {
        if is_missing(name) {
            continue;
        }
        let made = make(name, kind, "m-a").expect(name).unwrap();
        assert!(is_jpeg(&made), "{name}");
    }
    let folder = project.path().join(".cache/thumbs");
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    assert_eq!(make("stereo.wav", MediaKind::Audio, "m-b").unwrap(), None);
    assert_eq!(make("drawing.svg", MediaKind::Image, "m-c").unwrap(), None);
    assert!(make("text.mp4", MediaKind::Video, "m-d").is_err());
}

#[test]
fn a_kept_sound_is_the_decoded_one() {
    for (name, channels) in SOUNDS {
        let (file, shelf) = (open(name), SoundShelf::default());
        let mut decoder = shelf.sound(&file).unwrap().unwrap();
        let mut kept = shelf.sound(&file).unwrap().unwrap();
        assert_eq!(kept.info(), decoder.info(), "{name}");
        let all = read_all(&mut *kept);
        assert_eq!(all, read_all(&mut *decoder), "{name}");

        let channels = usize::from(channels);
        let samples = all.len() / channels;
        let mut random = Random::new(5);
        for _ in 0..6 {
            let at = random.below(samples - 1000);
            let mut piece = vec![0.0; 1000 * channels];
            assert_eq!(kept.read(at as u64, &mut piece).unwrap(), 1000, "{name}");
            assert_eq!(piece, all[at * channels..][..piece.len()], "{name}");
        }
        let past = kept.read(samples as u64 + 9, &mut vec![0.0; channels]);
        assert_eq!(past.unwrap(), 0, "{name}");
    }
}
