mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use uncut_audio::{
    AudioClock, AudioDevice, AudioError, BLOCK, DeviceEvent, HostTime, LiveMix, MakeDevice,
    Playout, RATE, SoundEvent,
};

use common::{no_ducking, opened, sound, timeline, track, wait_until};

const PERIOD: Duration = Duration::from_millis(10);

type Events = Arc<dyn Fn(DeviceEvent) + Send + Sync>;

/// What a fake device was started with. The test calls back when it wants to.
#[derive(Default)]
struct Bench {
    running: Mutex<Option<(Playout, Arc<AudioClock>, Events)>>,
    now: Mutex<u64>,
    is_missing: AtomicBool,
    starts: AtomicUsize,
}

struct FakeDevice(Arc<Bench>);

impl AudioDevice for FakeDevice {
    fn start(
        &mut self,
        playout: Playout,
        clock: Arc<AudioClock>,
        events: Events,
    ) -> Result<(), AudioError> {
        clock.set_delay(0.0);
        self.0.starts.fetch_add(1, Ordering::Relaxed);
        *self.0.running.lock().unwrap() = Some((playout, clock, events));
        Ok(())
    }

    fn stop(&mut self) -> Option<Playout> {
        let running = self.0.running.lock().unwrap().take();
        running.map(|(playout, ..)| playout)
    }
}

impl Bench {
    fn make(self: &Arc<Self>) -> MakeDevice {
        let bench = Arc::clone(self);
        Arc::new(move || {
            if bench.is_missing.load(Ordering::Relaxed) {
                return Err(AudioError::NoDevice);
            }
            Ok(Box::new(FakeDevice(Arc::clone(&bench))))
        })
    }

    fn is_running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    /// One callback of 10 ms, once the one before has been played.
    fn fill(&self) -> Vec<f32> {
        let mut now = self.now.lock().unwrap();
        sleep_until(*now);
        *now = (*now).max(HostTime::now().0);
        let mut out = [[0.0; 2]; BLOCK];
        let mut running = self.running.lock().unwrap();
        let (playout, ..) = running.as_mut().expect("a running device");
        playout.fill(&mut out, HostTime(*now));
        *now += PERIOD.as_nanos() as u64;
        out.iter().map(|sample| sample[0]).collect()
    }

    fn tell(&self, event: DeviceEvent) {
        let events = self.running.lock().unwrap().as_ref().unwrap().2.clone();
        events(event);
    }
}

/// To the microsecond, as a device calls. A sleeping thread wakes up a few milliseconds late.
fn sleep_until(time: u64) {
    let left = || Duration::from_nanos(time.saturating_sub(HostTime::now().0));
    std::thread::sleep(left().saturating_sub(Duration::from_millis(5)));
    while left() > Duration::ZERO {
        std::hint::spin_loop();
    }
}

struct Stage {
    bench: Arc<Bench>,
    live: LiveMix,
    events: Arc<Mutex<Vec<SoundEvent>>>,
}

impl Stage {
    fn new(tracks: &[Value]) -> Self {
        let bench = Arc::new(Bench::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&events);
        let note = Arc::new(move |event| noted.lock().unwrap().push(event));
        let live = LiveMix::new(opened(), Some(bench.make()), note);
        live.show(timeline(tracks), no_ducking());
        Self {
            bench,
            live,
            events,
        }
    }

    fn has_told(&self, event: &SoundEvent) -> bool {
        self.events.lock().unwrap().contains(event)
    }

    fn play_from(&self, sample: u64) {
        self.events.lock().unwrap().clear();
        self.live.cue(sample);
        wait_until("ready", || self.has_told(&SoundEvent::Ready(sample)));
        self.live.roll();
        wait_until("sound", || self.bench.fill()[BLOCK - 1] != 0.0);
        self.bench.fill();
    }
}

fn steady() -> Vec<Value> {
    vec![
        track("a", &[sound("one", "steady", 0, 1800)]),
        track("b", &[sound("two", "steady", 0, 1800)]),
    ]
}

#[test]
fn plays_what_was_cued_only_after_it_rolls() {
    let stage = Stage::new(&steady());
    stage.live.cue(4800);
    wait_until("ready", || stage.has_told(&SoundEvent::Ready(4800)));
    assert!(stage.bench.fill().iter().all(|side| *side == 0.0));
    assert_eq!(stage.live.clock().heard(HostTime::now()), None);
    stage.play_from(9600);
    let heard = stage.live.clock().heard(HostTime::now()).unwrap();
    assert!((9600.0..15_000.0).contains(&heard.sample), "{heard:?}");
}

#[test]
fn a_seek_and_a_pause_are_silent_within_one_callback() {
    let stage = Stage::new(&steady());
    for quiet in [LiveMix::pause, |live: &LiveMix| live.cue(96_000)] {
        stage.play_from(0);
        quiet(&stage.live);
        assert_eq!(stage.live.clock().heard(HostTime::now()), None);
        let fading = stage.bench.fill();
        assert!(fading[0] > 0.7 && fading[240..].iter().all(|side| *side == 0.0));
        assert!(stage.bench.fill().iter().all(|side| *side == 0.0));
    }
}

/// From the call until the crossfade has left a callback of 10 ms, the longest of 50 calls that
/// come at all times between two callbacks.
fn slowest_mute() -> Duration {
    let crossfade = Duration::from_millis(3);
    let mut muted = steady();
    muted[1]["mixer"] = json!({ "mute": true });
    let stage = Stage::new(&steady());
    let mut slowest = Duration::ZERO;
    for round in 0..50 {
        stage.live.show(timeline(&steady()), no_ducking());
        stage.play_from(round);
        std::thread::sleep(PERIOD.mul_f64(round as f64 / 50.0));
        let project = timeline(&muted);
        let asked = HostTime::now();
        stage.live.show(project, no_ducking());
        wait_until("mute", || {
            (stage.bench.fill()[BLOCK - 1] - 0.5).abs() < 0.01
        });
        let begun = *stage.bench.now.lock().unwrap() - PERIOD.as_nanos() as u64;
        slowest = slowest.max(Duration::from_nanos(begun - asked.0) + crossfade);
    }
    slowest
}

/// Three tries, because other programs may keep the mix thread from running.
#[test]
fn a_mute_is_heard_within_15_ms() {
    let mut tries = (0..3).map(|_| slowest_mute());
    let is_quick = |slowest: Duration| {
        println!("heard within {slowest:?}");
        slowest < Duration::from_millis(15)
    };
    assert!(tries.any(is_quick));
}

#[test]
fn a_device_that_changes_goes_on_with_its_new_delay() {
    let stage = Stage::new(&steady());
    stage.play_from(0);
    let before = stage.live.clock().heard(HostTime::now()).unwrap();
    stage.live.clock().set_delay(0.18);
    stage.bench.tell(DeviceEvent::Changed);
    let changed = SoundEvent::Device(DeviceEvent::Changed);
    wait_until("the change is told", || stage.has_told(&changed));
    assert_ne!(stage.bench.fill()[0], 0.0);
    let after = stage.live.clock().heard(HostTime::now()).unwrap();
    assert!(after.sample >= before.sample);
    assert_eq!(stage.bench.starts.load(Ordering::Relaxed), 1);
}

#[test]
fn a_lost_device_leaves_the_time_running() {
    let stage = Stage::new(&steady());
    stage.play_from(0);
    stage.bench.is_missing.store(true, Ordering::Relaxed);
    stage.bench.tell(DeviceEvent::Lost);
    wait_until("it stops", || !stage.bench.is_running());
    let clock = stage.live.clock();
    wait_until("two more seconds", || {
        let heard = clock.heard(HostTime::now());
        heard.is_some_and(|heard| heard.sample > 48_000.0)
    });
    stage.bench.is_missing.store(false, Ordering::Relaxed);
    stage.play_from(0);
    assert_eq!(stage.bench.starts.load(Ordering::Relaxed), 2);
}

#[test]
fn without_sound_the_host_keeps_the_time_and_no_device_starts() {
    let stage = Stage::new(&[]);
    stage.live.cue(480);
    stage.live.roll();
    let clock = stage.live.clock();
    wait_until("time", || clock.heard(HostTime::now()).is_some());
    let first = (HostTime::now(), clock.heard(HostTime::now()).unwrap());
    std::thread::sleep(Duration::from_millis(300));
    let then = (HostTime::now(), clock.heard(HostTime::now()).unwrap());
    let passed = (then.0.0 - first.0.0) as f64 / 1e9 * f64::from(RATE);
    let played = then.1.sample - first.1.sample;
    assert!(
        (played - passed).abs() < 100.0,
        "{played} in place of {passed}"
    );
    assert_eq!(stage.bench.starts.load(Ordering::Relaxed), 0);
}

#[test]
fn the_output_rests_after_a_pause() {
    let stage = Stage::new(&steady());
    stage.play_from(0);
    stage.live.pause();
    std::thread::sleep(Duration::from_millis(1000));
    assert!(stage.bench.is_running(), "a short pause keeps it warm");
    wait_until("it stops", || !stage.bench.is_running());
    stage.play_from(480);
}

#[test]
fn tells_levels_of_what_is_heard() {
    let stage = Stage::new(&steady());
    assert_eq!(stage.live.levels(), None);
    stage.play_from(0);
    let levels = stage.live.levels().unwrap();
    assert!((levels.tracks["a"][0] - 0.5).abs() < 1e-3);
    let limit = 0.794;
    assert!((levels.master.peak[0] - limit).abs() < 0.01, "{levels:?}");
}

#[test]
fn the_volume_changes_the_output_without_a_step_and_leaves_the_levels() {
    let stage = Stage::new(&steady());
    stage.play_from(0);
    let loud = stage.bench.fill()[BLOCK - 1];
    stage.live.set_volume(0.5);
    let fading = stage.bench.fill();
    let steps = fading.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(steps.fold(0.0, f32::max) < 0.01);
    assert!((stage.bench.fill()[0] - loud / 2.0).abs() < 1e-3);
    let levels = stage.live.levels().expect("it plays");
    assert!((levels.master.peak[0] - loud).abs() < 0.02);
}
