//! The device's callback has no time to wait for memory. An allocator that counts what the thread
//! that plays asks of it finds any use of it. The same goes for locks: `Playout` has none, and
//! both of its other ends are used while it plays.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::json;
use uncut_audio::{
    AudioClock, AudioDevice, AudioError, BLOCK, Cut, DeviceEvent, Feeder, HostTime, LiveMix,
    Playout, SoundEvent, playout,
};

mod common;

use common::{opened, sound, timeline, track, unmeasured, wait_until, with_effects};

struct Counting;

thread_local! {
    static IS_WATCHED: Cell<bool> = const { Cell::new(false) };
}
static USES: AtomicUsize = AtomicUsize::new(0);

fn count() {
    if IS_WATCHED.get() {
        USES.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: it hands every call on to the system's allocator as it is.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the promises that `alloc` asks for.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count();
        // SAFETY: the pointer came from the system's allocator with this layout.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn watched<T>(run: impl FnOnce() -> T) -> T {
    IS_WATCHED.set(true);
    let result = run();
    IS_WATCHED.set(false);
    result
}

fn callback(mut playout: Playout, is_over: &AtomicBool) -> usize {
    let mut out = [[0.0; 2]; 1024];
    let mut fills = 0;
    while !is_over.load(Ordering::Relaxed) {
        let count = [128, 480, 512, 1024][fills % 4];
        watched(|| playout.fill(&mut out[..count], HostTime::now()));
        fills += 1;
    }
    fills
}

/// Seeks, edits, a ring that runs empty and changes of the delay, as fast as they go.
fn make_trouble(feeder: &mut Feeder, clock: &AudioClock) {
    let block = [[0.25; 2]; BLOCK];
    let mut sample = 0;
    for round in 0..200_000_u64 {
        match round % 97 {
            0 => {
                feeder.cut(Cut::Silence);
                sample = round;
            }
            31 | 62 => {
                feeder.cut(Cut::Replace);
            }
            48 => clock.set_delay((round % 7) as f64 / 50.0),
            _ => {}
        }
        if feeder.push(sample, &block) {
            sample += BLOCK as u64;
        }
        clock.heard(HostTime::now());
    }
}

/// Calls back every 2 ms from a watched thread.
#[derive(Default)]
struct WatchedDevice {
    is_over: Arc<AtomicBool>,
    playing: Option<JoinHandle<Playout>>,
}

impl AudioDevice for WatchedDevice {
    fn start(
        &mut self,
        mut playout: Playout,
        clock: Arc<AudioClock>,
        _: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError> {
        clock.set_delay(0.0);
        self.is_over = Arc::default();
        let is_over = Arc::clone(&self.is_over);
        self.playing = Some(thread::spawn(move || {
            let mut out = [[0.0; 2]; 96];
            while !is_over.load(Ordering::Relaxed) {
                watched(|| playout.fill(&mut out, HostTime::now()));
                thread::sleep(Duration::from_millis(2));
            }
            playout
        }));
        Ok(())
    }

    fn stop(&mut self) -> Option<Playout> {
        self.is_over.store(true, Ordering::Relaxed);
        self.playing.take()?.join().ok()
    }
}

/// Every effect, another speed and the meters, while their settings change.
fn play_effects() {
    let dressed = |round: i32| {
        let mut fast = sound("one", "tone", 0, 600);
        fast["speed"] = json!(1.5);
        let effects = json!([
            { "module": "audio.denoise", "params": { "amount": f64::from(round) / 60.0 } },
            { "module": "audio.eq", "params": { "midGainDb": round % 12 } },
            { "module": "audio.compressor", "params": { "thresholdDb": -round } },
        ]);
        timeline(&[with_effects(track("a", &[fast]), effects)])
    };
    let is_ready = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&is_ready);
    let live = LiveMix::new(
        opened(),
        Some(Arc::new(|| Ok(Box::<WatchedDevice>::default()))),
        Arc::new(move |event| {
            told.fetch_or(matches!(event, SoundEvent::Ready(_)), Ordering::Relaxed);
        }),
    );
    live.show(dressed(0), unmeasured());
    live.cue(0);
    wait_until("ready", || is_ready.load(Ordering::Relaxed));
    live.roll();
    wait_until("sound", || live.levels().is_some());
    for round in 0..50 {
        live.show(dressed(round), unmeasured());
        thread::sleep(Duration::from_millis(10));
        wait_until("sound after an edit", || live.levels().is_some());
    }
}

#[test]
fn the_callback_never_asks_for_memory() {
    watched(|| drop(Vec::<u8>::with_capacity(1)));
    assert_eq!(USES.swap(0, Ordering::Relaxed), 2, "the allocator counts");

    let (mut feeder, playout, clock) = playout();
    let is_over = Arc::new(AtomicBool::new(false));
    let fills = thread::scope(|scope| {
        let playing = scope.spawn(|| callback(playout, &is_over));
        make_trouble(&mut feeder, &clock);
        is_over.store(true, Ordering::Relaxed);
        playing.join().unwrap()
    });
    assert!(fills > 1000, "only {fills} callbacks");
    play_effects();
    assert_eq!(USES.load(Ordering::Relaxed), 0);
}
