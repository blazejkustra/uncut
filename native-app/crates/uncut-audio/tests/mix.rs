mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use uncut_audio::{BLOCK, Missing, MixEngine};
use uncut_media::MediaError;

use common::{MINUTE, engine, finished, noise, open, read, sound, timeline, track, unmeasured};
use uncut_model::SpeedKey;
use uncut_model::speed::SpeedCurve;

const FRAME: usize = 1600;
/// A cut fades for as long, 3 ms.
const CUT_FADE: usize = 144;

#[test]
fn a_clip_begins_at_its_sample_and_fades_where_it_is_cut() {
    let mut mix = engine(&[track("a", &[sound("one", "noise", 1, 2)])]);
    let sound = read(20, |block| mix.read(block));
    assert!(sound[..FRAME].iter().all(|sample| *sample == [0.0; 2]));
    let faded = 2 * FRAME - 144;
    for (k, sample) in sound[FRAME..FRAME + faded].iter().enumerate() {
        assert_eq!(*sample, [noise(k as u64), noise(k as u64) / 2.0], "{k}");
    }
    assert!(sound[3 * FRAME - 1][0].abs() <= 1.0 / 144.0);
    assert!(sound[3 * FRAME..].iter().all(|sample| *sample == [0.0; 2]));
}

#[test]
fn a_cut_clip_sounds_like_the_whole_one() {
    let mut second = sound("two", "noise", 7, 50);
    second["in"] = json!(7);
    let mut cut = engine(&[track("a", &[sound("one", "noise", 0, 7), second])]);
    let mut whole = engine(&[track("a", &[sound("one", "noise", 0, 57)])]);
    let blocks = 57 * FRAME / BLOCK;
    assert!(read(blocks, |block| cut.read(block)) == read(blocks, |block| whole.read(block)));
}

#[test]
fn a_part_taken_out_leaves_no_click() {
    let mut second = sound("two", "steady", 7, 50);
    second["in"] = json!(20);
    let mut cut = engine(&[track("a", &[sound("one", "steady", 0, 7), second])]);
    let sound = read(20 * FRAME / BLOCK, |block| cut.read(block));
    let steps = sound.windows(2).map(|pair| (pair[1][0] - pair[0][0]).abs());
    assert!(steps.fold(0.0, f32::max) < 0.005);
    assert!(sound[7 * FRAME][0].abs() < 0.005);
}

#[test]
fn a_seek_gives_the_samples_that_playing_there_gives() {
    let mut resampled = sound("two", "slow-rate", 3, 90);
    resampled["speed"] = json!(1.37);
    resampled["keepPitch"] = json!(false);
    let tracks = [
        track("a", &[sound("one", "noise", 0, 100)]),
        track("b", &[resampled]),
    ];
    let mut straight = engine(&tracks);
    let played = read(300, |block| straight.read(block));
    let mut jumping = engine(&tracks);
    for at in [140_000, 12_345, 12_000, 60_001, 0] {
        jumping.seek(at as u64);
        let jumped = read(8, |block| jumping.read(block));
        let pairs = jumped.iter().flatten().zip(played[at..].iter().flatten());
        let farthest = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(farthest < 1e-6, "{farthest} from {at}");
    }
}

#[test]
fn a_finished_mix_seeks_to_the_sample_through_its_limiter() {
    let tracks = [track("a", &[sound("one", "noise", 0, 100)])];
    let mut straight = finished(&tracks);
    let played = read(40, |block| straight.read(block));
    let mut jumping = finished(&tracks);
    jumping.seek(5000);
    assert_eq!(jumping.position(), 5000);
    let jumped = read(20, |block| jumping.read(block));
    let settled = 2 * BLOCK;
    assert!(jumped[settled..] == played[5000 + settled..][..jumped.len() - settled]);
}

#[test]
fn a_finished_mix_ends_where_the_export_does() {
    let mut mix = finished(&[track("a", &[sound("one", "steady", 0, 100)])]);
    mix.end_at(Some(1000));
    let sound = read(3, |block| mix.read(block));
    assert!((sound[999][0] - 0.5).abs() < 1e-3);
    assert!(sound[1040..].iter().all(|sample| sample[0].abs() < 1e-3));
}

#[test]
fn an_edit_keeps_the_file_that_plays_open() {
    let count = Arc::new(AtomicUsize::new(0));
    let mut mix = MixEngine::new(open(Arc::clone(&count)));
    let quieter = |gain: f64| {
        let mut item = sound("one", "noise", 0, 300);
        item["gainDb"] = json!(gain);
        timeline(&[track("a", &[item])])
    };
    mix.set_timeline(quieter(0.0), unmeasured());
    read(30, |block| mix.read(block));
    for gain in [-1.0, -2.0, -3.0] {
        mix.set_timeline(quieter(gain), unmeasured());
        mix.go_back(mix.position() - 4 * BLOCK as u64);
        read(8, |block| mix.read(block));
    }
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

#[test]
fn a_file_that_breaks_is_silent_and_told_once() {
    let clips = [
        sound("one", "broken", 0, 60),
        sound("two", "lost", 60, 5),
        sound("three", "broken", 65, 60),
        sound("four", "none", 130, 5),
    ];
    let mut mix = engine(&[
        track("a", &clips),
        track("b", &[sound("on", "steady", 0, 150)]),
    ]);
    let mut errors = Vec::new();
    let sound = read(400, |block| {
        mix.read(block);
        errors.extend(mix.take_errors());
    });
    let broken = MediaError::Unreadable("it's broken".into());
    let lost = MediaError::NotFound("lost".into());
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.contains(&("broken".into(), broken)) && errors.contains(&("lost".into(), lost)));
    assert_eq!(sound[BLOCK][0], 1.0);
    assert_eq!(sound[59 * FRAME][0], 0.5);
}

#[test]
fn a_loop_goes_round_without_a_gap() {
    let mut looped = sound("one", "noise", 0, 4000);
    looped["loop"] = json!(true);
    let mut mix = engine(&[track("a", &[looped])]);
    let pass = 60 * 48_000;
    mix.seek(pass - 2 * 48_000);
    let sound = read(300, |block| mix.read(block));
    for (k, sample) in sound.iter().enumerate() {
        let place = (pass - 2 * 48_000 + k as u64) % pass;
        assert_eq!(sample[0], noise(place), "{k}");
    }
}

#[test]
fn says_what_it_leaves_out() {
    let mut backwards = sound("backwards", "unknown-length", 0, 30);
    backwards["type"] = json!("clip");
    backwards["reverse"] = json!(true);
    let mut muted = track("muted", &[backwards.clone()]);
    muted["items"][0]["id"] = json!("unheard");
    muted["mixer"] = json!({ "mute": true });
    let mix = engine(&[track("music", &[backwards]), muted]);
    assert_eq!(mix.missing(), [Missing::Reversed("backwards".into())]);
}

#[test]
fn levels_are_those_of_each_track_after_its_fader() {
    let mut quiet = sound("one", "steady", 0, 30);
    quiet["gainDb"] = json!(-20);
    let mut mix = engine(&[
        track("a", &[quiet]),
        track("b", &[sound("two", "steady", 0, 30)]),
    ]);
    read(1, |block| mix.read(block));
    let level = |track: &str| mix.levels()[track];
    assert!((level("a").peak[0] - 0.05).abs() < 1e-6 && (level("b").rms[1] - 0.25).abs() < 1e-6);
}

#[test]
fn a_reversed_clip_plays_its_backwards_copy_and_is_silent_without_one() {
    let clip = |media: &str| {
        json!({
            "id": media, "type": "clip", "media": media, "in": 900, "start": 0, "duration": 900,
            "reverse": true,
        })
    };
    let sound_of = |media: &str| {
        let mut mix = engine(&[track("a", &[clip(media)])]);
        read(20, |block| mix.read(block))
    };
    let sound = sound_of("noise");
    let expected = |k: usize| noise(48_000 * 30 - 1 - k as u64);
    for k in [0, 1, 700, 9000] {
        assert!((sound[k][0] - expected(k)).abs() < 1e-4, "sample {k}");
    }
    assert!(sound_of("steady").iter().all(|sample| *sample == [0.0; 2]));
}

#[test]
fn a_backwards_sound_plays_its_file_from_the_end() {
    let mut item = sound("one", "noise", 1, 600);
    item["in"] = json!(30);
    item["reverse"] = json!(true);
    let mut mix = engine(&[track("a", &[item])]);
    let last = 48_000 * 59 - 1;
    for second in [0, 5, 2, 12, 19] {
        let from = FRAME + 48_000 * second;
        mix.seek(from as u64);
        let sound = read(90, |block| mix.read(block));
        let faded = if second == 0 { CUT_FADE } else { 0 };
        for (k, sample) in sound.iter().enumerate().skip(faded) {
            let place = last - (48_000 * second + k) as u64;
            assert_eq!(*sample, [noise(place), noise(place) / 2.0], "{second} {k}");
        }
    }
}

#[test]
fn a_ramp_takes_the_sound_through_the_same_curve() {
    let ramps = [
        [(0.0, 1.0), (60.0, 0.2), (150.0, 1.0)],
        [(0.0, 0.3), (60.0, 10.0), (150.0, 0.3)],
    ];
    for ramp in ramps {
        let mut item = sound("one", "clock", 2, 150);
        item["in"] = json!(60);
        item["keepPitch"] = json!(false);
        let keys = ramp.map(|(frame, speed)| json!({ "frame": frame, "speed": speed }));
        item["speedKeys"] = json!(keys);
        let mut mix = engine(&[track("a", &[item])]);
        mix.seek(2 * FRAME as u64);
        let heard = read(150 * FRAME / BLOCK, |block| mix.read(block));

        let curve = SpeedCurve::new(&ramp.map(|(at, speed)| SpeedKey::new(at, speed))).unwrap();
        let whole = CUT_FADE..heard.len() - CUT_FADE;
        for (k, sample) in heard.iter().enumerate().filter(|(k, _)| whole.contains(k)) {
            let shown = 60.0 + curve.source_frames(k as f64 / FRAME as f64);
            let played = f64::from(sample[0] * MINUTE) / FRAME as f64;
            assert!(
                (played - shown).abs() < 0.002,
                "{ramp:?} {k}: {played} for {shown}"
            );
        }
    }
}
