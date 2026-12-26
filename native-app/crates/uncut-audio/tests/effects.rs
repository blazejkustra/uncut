mod common;

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_audio::{BLOCK, FinishedMix, MixEngine};

use common::stage::Stage;
use common::{
    TONE_STEP, engine, finished, largest_step, opened, read, sound, timeline, tone, track,
    unmeasured, with_effects,
};

fn all_effects(amount: f64) -> Value {
    json!([
        { "module": "audio.denoise", "params": { "amount": amount } },
        { "module": "audio.eq", "params": { "midGainDb": 12.0 * amount - 5.0, "midHz": 300 } },
        { "module": "audio.compressor", "params": { "thresholdDb": -40.0 * amount - 5.0, "releaseMs": 60 } },
    ])
}

fn dressed(media: &str, amount: f64) -> Vec<Value> {
    let clip = sound("one", media, 0, 600);
    vec![with_effects(track("a", &[clip]), all_effects(amount))]
}

fn farthest(one: &[[f32; 2]], other: &[[f32; 2]]) -> f32 {
    let pairs = one.as_flattened().iter().zip(other.as_flattened());
    pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

#[test]
fn a_seek_gives_what_playing_there_gives_with_effects_too() {
    let tracks = dressed("noise", 0.5);
    let mut straight = engine(&tracks);
    let played = read(400, |block| straight.read(block));
    let mut jumping = engine(&tracks);
    for at in [150_000, 96_123, 1000, 0] {
        jumping.seek(at as u64);
        let jumped = read(8, |block| jumping.read(block));
        let farthest = farthest(&jumped, &played[at..]);
        assert!(farthest < 2e-4, "{farthest} from {at}");
    }
}

#[test]
fn an_edit_while_playing_goes_on_as_if_nothing_happened() {
    let tracks = dressed("noise", 0.5);
    let mut straight = engine(&tracks);
    let played = read(200, |block| straight.read(block));
    let mut edited = engine(&tracks);
    read(150, |block| edited.read(block));
    let mut at = 150 * BLOCK;
    for _ in 0..5 {
        at -= 20 * BLOCK;
        edited.go_back(at as u64);
        edited.set_timeline(timeline(&tracks), unmeasured());
        let again = read(20, |block| edited.read(block));
        assert!(farthest(&again, &played[at..]) == 0.0, "from {at}");
    }
}

#[test]
fn effects_are_not_late() {
    let mut mix = engine(&[with_effects(
        track("a", &[sound("one", "tone", 0, 600)]),
        json!([{ "module": "audio.denoise", "params": { "amount": 1 } }]),
    )]);
    let sound = read(200, |block| mix.read(block));
    let difference = |shift: i64| -> f32 {
        let at = |k: u64| sound[k as usize][0] - tone(k.wrapping_add_signed(shift));
        (40_000..60_000).map(|k| at(k).powi(2)).sum()
    };
    let best = (-60..=60).min_by(|a, b| difference(*a).total_cmp(&difference(*b)));
    assert_eq!(best, Some(0));
}

#[test]
fn a_track_with_effects_is_silent_while_nothing_plays_on_it() {
    let clip = sound("one", "steady", 60, 30);
    let mut mix = engine(&[with_effects(track("a", &[clip]), all_effects(0.5))]);
    let sound = read(200, |block| mix.read(block));
    let frame_of_the_denoiser = 1800;
    assert!(
        sound[..96_000 - frame_of_the_denoiser]
            .iter()
            .all(|sample| *sample == [0.0; 2])
    );
}

#[test]
fn a_compressor_tells_how_far_it_goes_down() {
    let squeeze =
        json!([{ "module": "audio.compressor", "params": { "thresholdDb": -26.0, "ratio": 2 } }]);
    let mut mix = engine(&[with_effects(
        track("a", &[sound("one", "steady", 0, 600)]),
        squeeze,
    )]);
    read(100, |block| mix.read(block));
    let level = mix.levels()["a"];
    assert!((level.reduction_db + 9.99).abs() < 0.05, "{level:?}");
}

#[test]
fn another_speed_keeps_the_pitch() {
    let mut fast = sound("one", "tone", 0, 300);
    fast["speed"] = json!(1.5);
    let mut mix = engine(&[track("a", &[fast])]);
    let sound = read(200, |block| mix.read(block));
    let is_rising = |pair: &&[[f32; 2]]| pair[0][0] < 0.0 && pair[1][0] >= 0.0;
    let periods = sound[..96_000].windows(2).filter(is_rising).count();
    assert!((439..=441).contains(&periods), "{periods} periods in 2 s");
    let left: Vec<_> = sound.iter().map(|sample| sample[0]).collect();
    assert!(largest_step(&left) < 1.1 * TONE_STEP);
}

/// Settings change as fast as a slider sends them, and an effect comes and goes.
#[test]
fn changes_while_playing_do_not_click() {
    let stage = Stage::new(&dressed("tone", 0.5));
    stage.play_from(48_000);
    let mut out = Vec::new();
    for round in 0..60 {
        let amount = f64::from(round % 20) / 20.0;
        let mut tracks = dressed("tone", amount);
        if round % 15 == 14 {
            tracks[0]["mixer"]["effects"][1]["bypass"] = json!(true);
        }
        stage.live.show(timeline(&tracks), unmeasured());
        for _ in 0..2 {
            out.extend(stage.bench.fill());
        }
    }
    let loudest_gain = 10_f32.powf(7.0 / 20.0);
    let step = largest_step(&out);
    assert!(step < 2.0 * loudest_gain * TONE_STEP, "a step of {step}");
    let longest_silence = out.split(|side| side.abs() > 1e-4).map(<[f32]>::len).max();
    assert!(
        longest_silence < Some(BLOCK / 10),
        "{longest_silence:?} silent samples"
    );
}

#[test]
fn preview_and_export_read_the_same_samples() {
    let tracks = dressed("noise", 0.7);
    let mut export = finished(&tracks);
    let written = read(100, |block| export.read(block));
    let mut preview = FinishedMix::new(opened());
    preview.set_timeline(timeline(&tracks), unmeasured());
    read(3, |block| preview.read(block));
    preview.set_loudness_gain(0.0);
    preview.go_back(0);
    assert!(read(100, |block| preview.read(block)) == written);
}

#[test]
fn the_effects_know_nothing_of_what_came_before_a_seek() {
    let tracks = dressed("noise", 0.5);
    let mut fresh = engine(&tracks);
    fresh.seek(48_000);
    let expected = read(20, |block| fresh.read(block));
    let mut used = MixEngine::new(opened());
    used.set_timeline(timeline(&dressed("steady", 1.0)), Arc::default());
    used.seek(47_000);
    read(20, |block| used.read(block));
    used.set_timeline(timeline(&tracks), Arc::default());
    used.seek(48_000);
    assert!(read(20, |block| used.read(block)) == expected);
}
