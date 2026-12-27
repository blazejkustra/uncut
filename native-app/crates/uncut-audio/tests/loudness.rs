mod common;

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_audio::{LoudnessError, LoudnessMeter, loudness_gain};
use uncut_media::tools::Tools;
use uncut_media::{Cancel, MediaError};

use common::{noise, opened, sound, timeline, tone, track, unmeasured};

type Sound = Vec<[f32; 2]>;

/// What ffmpeg's ebur128 says of a sound: its loudness and its true peak.
fn ffmpeg_says(sound: &Sound) -> (f64, f64) {
    let tools = Tools::from_environment();
    let mut ffmpeg = Command::new(tools.ffmpeg().expect("ffmpeg"))
        .args(["-hide_banner", "-nostats", "-f", "f32le", "-ar", "48000"])
        .args(["-ac", "2", "-i", "pipe:0", "-af"])
        .args(["ebur128=peak=true:framelog=quiet", "-f", "null", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let sides = sound.as_flattened().iter();
    let bytes: Vec<u8> = sides.flat_map(|side| side.to_le_bytes()).collect();
    ffmpeg.stdin.take().unwrap().write_all(&bytes).unwrap();
    let said = ffmpeg.wait_with_output().unwrap();
    let said = String::from_utf8(said.stderr).unwrap();
    let summary = said.rsplit_once("Summary:").unwrap().1;
    let number = |name: &str| {
        let rest = summary.split_once(name).unwrap().1;
        rest.split_whitespace().next().unwrap().parse().unwrap()
    };
    (number("I:"), number("Peak:"))
}

fn made(seconds: usize, sample: impl Fn(u64) -> [f32; 2]) -> Sound {
    (0..seconds as u64 * 48_000).map(sample).collect()
}

/// Without the highest tones, whose peaks between the samples depend on who works them out.
fn soft_noise(at: u64) -> f32 {
    (noise(at) + noise(at + 1)) / 2.0
}

/// Loud and quiet parts, so that the gates have work, and peaks between the samples.
#[test]
fn a_loudness_is_the_one_that_ffmpeg_measures() {
    let quarter = |k: u64| if (k / 2).is_multiple_of(2) { 0.7 } else { -0.7 };
    let sounds = [
        made(8, |k| [tone(k), tone(k)]),
        made(8, |k| [soft_noise(k), soft_noise(k + 7) * 0.3]),
        made(12, |k| {
            let gain = [1.0, 0.01, 0.2, 0.0][(k / 100_000 % 4) as usize];
            [tone(k) * gain, soft_noise(k) * gain]
        }),
        made(3, |k| [quarter(k) * (k as f32 / 48_000.0).min(1.0), 0.0]),
    ];
    for (place, sound) in sounds.iter().enumerate() {
        let mut meter = LoudnessMeter::default();
        meter.add(sound);
        let own = meter.loudness().unwrap();
        let (lufs, peak) = ffmpeg_says(sound);
        println!("{place}: {own:?}, ffmpeg {lufs} LUFS, {peak} dBTP");
        assert!(
            (own.lufs - lufs).abs() < 0.101,
            "{place}: {own:?} for {lufs}"
        );
        assert!(
            (own.true_peak_db - peak).abs() < 0.301,
            "{place}: {own:?} for {peak}"
        );
    }
}

fn gain_of(tracks: &[Value], target: f64) -> Option<uncut_audio::LoudnessGain> {
    let never = Cancel::default();
    let second = 48_000;
    let timeline = timeline(tracks);
    let gain = loudness_gain(
        opened(),
        &timeline,
        unmeasured(),
        10 * second,
        target,
        &never,
    );
    gain.unwrap()
}

#[test]
fn a_gain_brings_the_mix_to_its_target() {
    let tracks = [track("a", &[sound("one", "tone", 0, 300)])];
    let gain = gain_of(&tracks, -20.0).unwrap();
    assert!(
        (gain.mix_lufs + gain.gain_db + 20.0).abs() < 0.011,
        "{gain:?}"
    );
    let noisy = [track("a", &[sound("one", "noise", 0, 300)])];
    let gain = gain_of(&noisy, -6.5).unwrap();
    assert!((gain.lufs + 6.5).abs() < 0.21, "{gain:?}");
    assert!(gain.gain_db > -6.5 - gain.mix_lufs + 0.1, "{gain:?}");
}

#[test]
fn silence_and_a_cancelled_search_have_no_gain() {
    assert_eq!(gain_of(&[], -14.0), None);
    let far_away = [track("a", &[sound("one", "tone", 900, 30)])];
    assert_eq!(gain_of(&far_away, -14.0), None);
    let cancelled = Cancel::default();
    cancelled.cancel();
    let tracks = timeline(&[track("a", &[sound("one", "tone", 0, 300)])]);
    let gain = loudness_gain(opened(), &tracks, Arc::default(), 48_000, -14.0, &cancelled);
    assert_eq!(gain.unwrap(), None);
}

#[test]
fn a_mix_without_one_of_its_sounds_has_no_loudness() {
    let tracks = [
        track("a", &[sound("one", "tone", 0, 300)]),
        track("b", &[sound("two", "lost", 0, 300)]),
    ];
    let never = Cancel::default();
    let gain = loudness_gain(
        opened(),
        &timeline(&tracks),
        unmeasured(),
        48_000,
        -14.0,
        &never,
    );
    let Err(LoudnessError::Media(media, MediaError::NotFound(_))) = gain else {
        panic!("{gain:?}");
    };
    assert_eq!(media, "lost");
}

#[test]
fn the_effects_are_measured_too() {
    let clip = sound("one", "tone", 0, 300);
    let louder = json!([{ "module": "audio.compressor", "params": { "ratio": 1, "makeupDb": 6 } }]);
    let plain = gain_of(&[track("a", std::slice::from_ref(&clip))], -20.0).unwrap();
    let dressed = common::with_effects(track("a", &[clip]), louder);
    let dressed = gain_of(&[dressed], -20.0).unwrap();
    assert!((plain.gain_db - dressed.gain_db - 6.0).abs() < 0.11);
}
