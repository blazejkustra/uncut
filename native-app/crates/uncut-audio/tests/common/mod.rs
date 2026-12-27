#![allow(dead_code)]

pub mod stage;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_audio::{BLOCK, Block, FinishedMix, MixEngine, OpenSound};
use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_core::source::ReversedRange;
use uncut_media::{MediaError, SoundInfo, SoundSource};
use uncut_model::Project;

/// A file whose sample `at` is `sound(at)` on the left and half of it on the right.
struct Made {
    sound: fn(u64) -> f32,
    info: SoundInfo,
    /// Reading from here on fails.
    broken_from: Option<u64>,
}

impl SoundSource for Made {
    fn info(&self) -> SoundInfo {
        self.info
    }

    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
        if self.broken_from.is_some_and(|from| at >= from) {
            return Err(MediaError::Unreadable("it's broken".into()));
        }
        let left = self.info.samples.saturating_sub(at);
        let count = left.min(into.len() as u64 / 2) as usize;
        let (samples, _) = into.as_chunks_mut();
        for (k, sample) in samples.iter_mut().take(count).enumerate() {
            let value = (self.sound)(at + k as u64);
            *sample = [value, value / 2.0];
        }
        Ok(count)
    }
}

/// Media by name: `steady` is always 0.5, `noise` never repeats, `tone` is one, `clock` tells
/// how far it is, `broken` can't be read after a
/// second and `none` has no sound. Each lasts a minute.
pub fn open(opened: Arc<AtomicUsize>) -> OpenSound {
    Arc::new(move |id, reversed| {
        opened.fetch_add(1, Ordering::Relaxed);
        let sound: fn(u64) -> f32 = match id.as_str() {
            "noise" if reversed == Some(REVERSED) => backwards,
            _ if reversed.is_some() => return Ok(None),
            "steady" | "broken" => |_| 0.5,
            "noise" | "slow-rate" => noise,
            "tone" => tone,
            "clock" => |at| at as f32 / MINUTE,
            "none" => return Ok(None),
            _ => return Err(MediaError::NotFound(id.clone())),
        };
        let rate = if id == "slow-rate" { 44_100 } else { 48_000 };
        Ok(Some(Box::new(Made {
            sound,
            info: SoundInfo {
                rate,
                channels: 2,
                samples: u64::from(rate) * 60,
            },
            broken_from: (id == "broken").then_some(48_000),
        })))
    })
}

/// The part of a reversed clip that plays the first 30 seconds of its media.
pub const REVERSED: ReversedRange = ReversedRange {
    from: 0.0,
    to: 900.0,
};

/// In samples.
pub const MINUTE: f32 = 48_000.0 * 60.0;

fn backwards(at: u64) -> f32 {
    noise(48_000 * 30 - 1 - at)
}

pub fn opened() -> OpenSound {
    open(Arc::default())
}

pub fn noise(at: u64) -> f32 {
    let mixed = (at + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mixed = (mixed ^ (mixed >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((mixed >> 40) as f32 / (1_u64 << 24) as f32 - 0.5) * 0.8
}

/// 220 Hz, -10 dB.
pub fn tone(at: u64) -> f32 {
    let turn = std::f64::consts::TAU * 220.0 * at as f64 / 48_000.0;
    (0.316 * turn.sin()) as f32
}

/// The most that two samples in a row of `tone` differ.
pub const TONE_STEP: f32 = 0.316 * std::f32::consts::TAU * 220.0 / 48_000.0;

/// The largest difference of two samples in a row.
pub fn largest_step(sound: &[f32]) -> f32 {
    let steps = sound.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

pub fn with_effects(mut track: Value, effects: Value) -> Value {
    track["mixer"] = json!({ "effects": effects });
    track
}

pub fn sound(id: &str, media: &str, start: u32, duration: u32) -> Value {
    json!({
        "id": id, "type": "audio", "media": media, "in": 0, "start": start, "duration": duration,
    })
}

pub fn track(id: &str, items: &[Value]) -> Value {
    json!({ "id": id, "kind": "audio", "name": id, "items": items })
}

fn media(id: &str, probe: Value) -> Value {
    json!({ "id": id, "name": id, "path": format!("{id}.wav"), "kind": "audio", "probe": probe })
}

/// At 30 frames a second, 1600 samples each.
pub fn timeline(tracks: &[Value]) -> Arc<Timeline> {
    let known = [
        "steady",
        "noise",
        "tone",
        "clock",
        "slow-rate",
        "broken",
        "none",
        "lost",
    ]
    .map(|id| media(id, json!({ "frames": 1800, "hasAudio": true })));
    let unknown_length = media("unknown-length", json!({ "hasAudio": true }));
    let media = [&known[..], &[unknown_length]].concat();
    let project = json!({
        "format": "uncut/0",
        "name": "test",
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "tracks": tracks,
        "media": media,
    });
    let project = Project::from_file_text(&project.to_string()).unwrap();
    Arc::new(Timeline::new(&Arc::new(project)))
}

pub fn unmeasured() -> Arc<Measured> {
    Arc::default()
}

pub fn engine(tracks: &[Value]) -> MixEngine {
    let mut engine = MixEngine::new(opened());
    engine.set_timeline(timeline(tracks), unmeasured());
    engine
}

pub fn finished(tracks: &[Value]) -> FinishedMix {
    let mut mix = FinishedMix::new(opened());
    mix.set_timeline(timeline(tracks), unmeasured());
    mix
}

pub fn read(blocks: usize, mut next: impl FnMut(&mut Block)) -> Vec<[f32; 2]> {
    let mut sound = Vec::new();
    for _ in 0..blocks {
        let mut block = [[0.0; 2]; BLOCK];
        next(&mut block);
        sound.extend(block);
    }
    sound
}

pub fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
