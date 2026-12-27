use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use serde_json::{Value, json};
use uncut_media::{SoundInfo, SoundSource};
use uncut_model::Project;

use super::*;
use crate::{BLOCK, Playout, RATE};

/// 10 ms, the time of a block and of a callback.
const PERIOD: Duration = Duration::from_millis(10);
const FULL: u64 = 20;

/// 220 Hz, -10 dB.
fn tone(at: u64) -> f32 {
    let turn = std::f64::consts::TAU * 220.0 * at as f64 / f64::from(RATE);
    (0.316 * turn.sin()) as f32
}

/// The most that two samples in a row of `tone` differ.
const TONE_STEP: f32 = 0.316 * std::f32::consts::TAU * 220.0 / RATE as f32;

/// `tone`, or always 0.5.
struct Made {
    is_tone: bool,
}

impl SoundSource for Made {
    fn info(&self) -> SoundInfo {
        SoundInfo {
            rate: RATE,
            channels: 2,
            samples: u64::from(RATE) * 60,
        }
    }

    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
        let (samples, _) = into.as_chunks_mut::<2>();
        for (at, sample) in (at..).zip(samples) {
            *sample = [if self.is_tone { tone(at) } else { 0.5 }; 2];
        }
        Ok(into.len() / 2)
    }
}

/// A device that leaves its callbacks to the test.
struct HandsOver(Sender<Playout>);

impl AudioDevice for HandsOver {
    fn start(
        &mut self,
        playout: Playout,
        _: Arc<AudioClock>,
        _: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError> {
        self.0.send(playout).map_err(|_| AudioError::NoDevice)
    }

    fn stop(&mut self) -> Option<Playout> {
        None
    }
}

fn track(id: &str, media: &str, mixer: Value) -> Value {
    json!({
        "id": id, "kind": "audio", "name": id, "mixer": mixer,
        "items": [{
            "id": format!("in-{id}"), "type": "audio", "media": media,
            "in": 0, "start": 0, "duration": 1800,
        }],
    })
}

fn timeline(tracks: &[Value]) -> Arc<Timeline> {
    let probe = json!({ "frames": 1800, "hasAudio": true });
    let media = ["steady", "tone", "late"].map(|id| {
        json!({ "id": id, "name": id, "path": format!("{id}.wav"), "kind": "audio", "probe": probe })
    });
    let project = json!({
        "format": "uncut/0", "name": "test",
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": media, "tracks": tracks,
    });
    let project = Project::from_file_text(&project.to_string()).unwrap();
    Arc::new(Timeline::new(&Arc::new(project)))
}

fn two_sounds(is_second_muted: bool) -> Arc<Timeline> {
    timeline(&[
        track("a", "steady", json!({})),
        track("b", "steady", json!({ "mute": is_second_muted })),
    ])
}

fn with_effects(amount: f64, is_one_off: bool) -> Arc<Timeline> {
    let effects = json!([
        { "module": "audio.denoise", "params": { "amount": amount } },
        {
            "module": "audio.eq", "bypass": is_one_off,
            "params": { "midGainDb": 12.0 * amount - 5.0, "midHz": 300 },
        },
        {
            "module": "audio.compressor",
            "params": { "thresholdDb": -40.0 * amount - 5.0, "releaseMs": 60 },
        },
    ]);
    timeline(&[track("a", "tone", json!({ "effects": effects }))])
}

fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let tries = 10_000;
    let is_there = (0..tries).any(|_| {
        thread::sleep(Duration::from_millis(1));
        is_so()
    });
    assert!(is_there, "never: {what}");
}

fn callback(playout: &mut Playout) -> [f32; BLOCK] {
    let mut out = [[0.0; 2]; BLOCK];
    playout.fill(&mut out, HostTime::now());
    out.map(|sample| sample[0])
}

/// The first callback was made just now, and the mix thread rests: it is as far ahead as it goes.
fn playing(timeline: Arc<Timeline>) -> (LiveMix, Playout) {
    playing_with(timeline, Arc::default())
}

/// The mix thread can't open `late`, which has no sound, while somebody holds the lock.
fn playing_with(timeline: Arc<Timeline>, late: Arc<Mutex<()>>) -> (LiveMix, Playout) {
    let (give, given) = channel();
    let device: MakeDevice = Arc::new(move || Ok(Box::new(HandsOver(give.clone()))));
    let open: OpenSound = Arc::new(move |media, _| {
        if media == "late" {
            drop(late.lock());
            return Ok(None);
        }
        let is_tone = media == "tone";
        Ok(Some(Box::new(Made { is_tone })))
    });
    let live = LiveMix::new(open, Some(device), Arc::new(|_| {}));
    live.show(timeline, Arc::default());
    live.cue(0);
    live.roll();
    let mut playout = given.recv_timeout(Duration::from_secs(10)).unwrap();
    wait_until("sound", || callback(&mut playout)[BLOCK - 1] != 0.0);
    let last = FULL * BLOCK as u64;
    wait_until("200 ms ahead", || {
        let recent = locked(&live.recent);
        recent.back().is_some_and(|levels| levels.sample == last)
    });
    (live, playout)
}

/// In samples of the device, from a mute that just missed a callback until it is heard. Somebody
/// reads the levels all the while, which may not hold up the sound.
#[test]
fn a_mute_is_heard_within_15_ms() {
    let (live, mut playout) = playing(two_sounds(false));
    thread::sleep(PERIOD);
    let levels = locked(&live.recent);
    live.show(two_sounds(true), Arc::default());
    let heard = samples_until_quiet(&mut playout);
    drop(levels);
    assert!(heard < 15 * RATE as usize / 1000, "after {heard} samples");
}

/// The callback comes as soon as one block of the new mix is there.
fn samples_until_quiet(playout: &mut Playout) -> usize {
    wait_until("one block of the new mix", || {
        playout.newer_mix(BLOCK).is_some()
    });
    let is_quiet = |sample: &f32| *sample < 0.51;
    let mut passed = BLOCK;
    loop {
        let sound = callback(playout);
        if let Some(first) = sound.iter().position(is_quiet) {
            assert!(sound[first..].iter().all(is_quiet));
            return passed + first;
        }
        passed += BLOCK;
    }
}

/// Settings change as fast as a slider sends them, and an effect comes and goes.
#[test]
fn changes_while_playing_do_not_click() {
    let (live, mut playout) = playing(with_effects(0.5, false));
    let mut out = Vec::new();
    for round in 0..60 {
        let amount = f64::from(round % 20) / 20.0;
        live.show(with_effects(amount, round % 15 == 14), Arc::default());
        wait_until("the changed mix", || playout.newer_mix(3 * BLOCK).is_some());
        for _ in 0..2 {
            out.extend(callback(&mut playout));
        }
    }
    let loudest_gain = 10_f32.powf(7.0 / 20.0);
    let steps = out.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    let step = steps.fold(0.0, f32::max);
    assert!(step < 2.0 * loudest_gain * TONE_STEP, "a step of {step}");
    let longest_silence = out.split(|side| side.abs() > 1e-4).map(<[f32]>::len).max();
    assert!(
        longest_silence < Some(BLOCK / 10),
        "{longest_silence:?} silent samples"
    );
}

/// All of them wait while the mix thread opens a file of the first one. The last one mutes.
#[test]
fn the_last_of_many_changes_wins_however_fast_they_come() {
    let late = Arc::default();
    let (live, mut playout) = playing_with(two_sounds(false), Arc::clone(&late));
    let opening = late.lock().unwrap();
    let with_late = [
        track("a", "steady", json!({})),
        track("b", "steady", json!({})),
        track("c", "late", json!({})),
    ];
    live.show(timeline(&with_late), Arc::default());
    for _ in 0..5 {
        live.show(two_sounds(false), Arc::default());
    }
    live.show(two_sounds(true), Arc::default());
    let last = live.clock.cuts.now().newest;
    live.roll();
    live.order(Order::Quit);
    drop(opening);
    wait_until("the end", || live.orders.send(Order::Roll).is_err());
    assert_eq!(playout.newer_mix(2 * BLOCK), Some(last));
    assert!(callback(&mut playout)[BLOCK - 1] < 0.51);
}
