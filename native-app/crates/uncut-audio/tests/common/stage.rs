//! A mix that plays on a device whose callbacks the test makes.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use uncut_audio::{
    AudioClock, AudioDevice, AudioError, BLOCK, DeviceEvent, HostTime, LiveMix, MakeDevice,
    Playout, SoundEvent,
};

use super::{opened, timeline, unmeasured, wait_until};

pub const PERIOD: Duration = Duration::from_millis(10);

type Events = Arc<dyn Fn(DeviceEvent) + Send + Sync>;

/// What a fake device was started with. The test calls back when it wants to.
#[derive(Default)]
pub struct Bench {
    running: Mutex<Option<(Playout, Arc<AudioClock>, Events)>>,
    pub now: Mutex<u64>,
    pub is_missing: AtomicBool,
    pub starts: AtomicUsize,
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

    pub fn is_running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    /// One callback of 10 ms, once the one before has been played.
    pub fn fill(&self) -> Vec<f32> {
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

    pub fn tell(&self, event: DeviceEvent) {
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

pub struct Stage {
    pub bench: Arc<Bench>,
    pub live: LiveMix,
    events: Arc<Mutex<Vec<SoundEvent>>>,
}

impl Stage {
    pub fn new(tracks: &[Value]) -> Self {
        let bench = Arc::new(Bench::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&events);
        let note = Arc::new(move |event| noted.lock().unwrap().push(event));
        let live = LiveMix::new(opened(), Some(bench.make()), note);
        live.show(timeline(tracks), unmeasured());
        Self {
            bench,
            live,
            events,
        }
    }

    pub fn has_told(&self, event: &SoundEvent) -> bool {
        self.events.lock().unwrap().contains(event)
    }

    pub fn play_from(&self, sample: u64) {
        self.events.lock().unwrap().clear();
        self.live.cue(sample);
        wait_until("ready", || self.has_told(&SoundEvent::Ready(sample)));
        self.live.roll();
        wait_until("sound", || self.bench.fill()[BLOCK - 1] != 0.0);
        self.bench.fill();
    }
}
