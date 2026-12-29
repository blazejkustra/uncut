//! The settings of effects change as fast as a slider sends them. The sound may not break off.

use std::f64::consts::TAU;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use uncut_audio::BLOCK;

use crate::speaker::{Callback, PERIOD, play};
use crate::{dressed, project};

pub const STEPS: usize = 20;
const CHANGES: usize = 1200;
/// A pointer that tells of 120 places a second.
pub const EVERY: Duration = Duration::from_micros(8333);
/// Samples in a row, 1 ms.
const SILENCE: usize = 48;
const LEVEL: f32 = 0.03;
/// Twice what two samples in a row of the tone of a track differ when the effects make it louder by
/// 7 dB, as they do at most.
const MOST_STEP: f32 = 2.0 * 2.24 * LEVEL * std::f32::consts::TAU * 220.0 / 48_000.0;

pub fn go_on_playing(tracks: usize) -> bool {
    let settings: Vec<_> = (0..STEPS)
        .map(|step| {
            let amount = step as f64 / STEPS as f64;
            let track = |k| dressed(&format!("t{k}"), "sound", amount);
            project(&(0..tracks).map(track).collect::<Vec<_>>())
        })
        .collect();
    let (live, heard) = play(Arc::clone(&settings[0]), tone);
    sleep(PERIOD * 30);
    heard.take();
    for timeline in settings.iter().cycle().take(CHANGES) {
        live.show(Arc::clone(timeline), Arc::default());
        sleep(EVERY);
    }
    let (broken, count) = breaks(&heard.take(), tracks as f32 * MOST_STEP);
    println!(
        "{tracks} tracks, {CHANGES} changes: the sound breaks off in {broken} of {count} callbacks"
    );
    broken == 0
}

/// In how many of the callbacks the sound is missing or jumps.
fn breaks(callbacks: &[Callback], most_step: f32) -> (usize, usize) {
    let mut last = callbacks[0].1[0];
    let is_broken = |(_, sound): &&Callback| {
        let steps = sound.iter().map(|sample| {
            let before = std::mem::replace(&mut last, *sample);
            (sample - before).abs()
        });
        steps.fold(0.0, f32::max) > most_step || is_missing(sound)
    };
    (callbacks.iter().filter(is_broken).count(), callbacks.len())
}

fn is_missing(sound: &[f32; BLOCK]) -> bool {
    let silences = sound.chunk_by(|a, b| a.abs() < 1e-4 && b.abs() < 1e-4);
    silences.map(<[f32]>::len).max() >= Some(SILENCE)
}

fn tone(at: u64) -> f32 {
    (f64::from(LEVEL) * (TAU * 220.0 * at as f64 / 48_000.0).sin()) as f32
}
