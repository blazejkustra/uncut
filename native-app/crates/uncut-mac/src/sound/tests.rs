//! With the real output of this Mac, muted: the device gets silence, and its volume and the choice
//! of the output stay as they are.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uncut_audio::{AudioDevice, BLOCK, Cut, DeviceEvent, HostTime, playout};

use super::hardware::Device;
use super::unit::{Render, Unit};
use super::{Player, SystemOutput};

/// Counts what CoreAudio's own thread asks of Rust's allocator. That is, in the callback.
struct Counting;

static USES: AtomicUsize = AtomicUsize::new(0);

fn is_device_thread() -> bool {
    let mut name = [0_u8; 64];
    // SAFETY: the name is written with its end into the 64 bytes given.
    unsafe { libc::pthread_getname_np(libc::pthread_self(), name.as_mut_ptr().cast(), name.len()) };
    name.starts_with(b"com.apple.audio.IOThread")
}

// SAFETY: it hands every call on to the system's allocator as it is.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        USES.fetch_add(usize::from(is_device_thread()), Ordering::Relaxed);
        // SAFETY: the caller keeps the promises that `alloc` asks for.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        USES.fetch_add(usize::from(is_device_thread()), Ordering::Relaxed);
        // SAFETY: the pointer came from the system's allocator with this layout.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(5), "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Notes when each callback comes and what it's for, and asks for memory once.
struct Careless(Arc<Mutex<Vec<(HostTime, HostTime, usize)>>>);

impl Render for Careless {
    fn render(&mut self, out: &mut [[f32; 2]], at_hardware: HostTime) {
        out.fill([0.0; 2]);
        let mut calls = self.0.lock().unwrap();
        calls.push((HostTime::now(), at_hardware, out.len()));
    }
}

/// One test, so that no other one plays at the same time.
#[test]
fn plays_on_this_mac_without_a_sound() {
    let Some(device) = Device::default_output() else {
        println!("NOT CHECKED: this Mac has no sound output");
        return;
    };
    asks_for_sound_as_early_as_its_delays_say(device);
    follows_the_buffer_without_asking_for_memory(device);
}

fn asks_for_sound_as_early_as_its_delays_say(device: Device) {
    device.use_short_buffer();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let Ok(unit) = Unit::start(Careless(Arc::clone(&calls))) else {
        panic!("the output doesn't start");
    };
    wait_until("100 callbacks", || calls.lock().unwrap().len() >= 100);
    let delays = device.delays().unwrap();
    unit.stop();
    assert!(
        USES.swap(0, Ordering::Relaxed) > 0,
        "the allocator counts here"
    );
    let calls = calls.lock().unwrap();
    let early = calls[50..]
        .iter()
        .map(|(now, at, _)| at.0 as f64 - now.0 as f64);
    let early = early.sum::<f64>() / (calls.len() - 50) as f64 / 1e9;
    println!("{device:?} {delays:?}");
    println!(
        "asks for {} samples, {:.2} ms before they get to the hardware; buffer and safety offset are {:.2} ms, all of the way {:.2} ms",
        calls[60].2,
        early * 1e3,
        delays.lead() * 1e3,
        delays.whole() * 1e3,
    );
    assert!((early - delays.lead()).abs() < 0.005);
}

fn follows_the_buffer_without_asking_for_memory(device: Device) {
    let (mut feeder, playout, clock) = playout();
    let events = Arc::new(Mutex::new(Vec::new()));
    let noted = Arc::clone(&events);
    let mut output = SystemOutput::muted();
    let note = Arc::new(move |event| noted.lock().unwrap().push(event));
    output.start(playout, Arc::clone(&clock), note).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    events.lock().unwrap().clear();
    let short = clock.delay();

    let mut sample = 0;
    let mut play = |seconds: f64| {
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < seconds {
            while feeder.push(sample, &[[0.1; 2]; BLOCK]) {
                sample += BLOCK as u64;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    play(0.5);
    let first = (HostTime::now(), clock.heard(HostTime::now()).unwrap());
    play(1.0);
    let then = (HostTime::now(), clock.heard(HostTime::now()).unwrap());
    let passed = (then.0.0 - first.0.0) as f64 / 1e9 * 48_000.0;
    let played = then.1.sample - first.1.sample;
    println!("{played:.0} samples heard while {passed:.0} passed");
    assert!((played - passed).abs() < 100.0);

    assert!(device.use_buffer(1024.0));
    play(0.5);
    assert_eq!(*events.lock().unwrap(), [DeviceEvent::Changed]);
    println!(
        "delay {:.2} ms, then {:.2} ms",
        short * 1e3,
        clock.delay() * 1e3
    );
    assert!(clock.delay() > short + 0.005);
    let after = clock.heard(HostTime::now()).unwrap();
    assert!(after.sample > then.1.sample);

    feeder.cut(Cut::Silence);
    assert_eq!(clock.heard(HostTime::now()), None);
    std::thread::sleep(Duration::from_millis(50));
    assert!(output.stop().is_some());
    assert_eq!(USES.load(Ordering::Relaxed), 0, "asked for in the callback");
    device.use_short_buffer();
}

#[test]
fn a_muted_player_gives_silence() {
    let (mut feeder, playout, _clock) = playout();
    for k in 0..10 {
        feeder.push(k * BLOCK as u64, &[[0.5; 2]; BLOCK]);
    }
    let mut player = Player {
        playout,
        way: Arc::default(),
        is_muted: true,
        listener: None,
    };
    let mut out = [[9.0; 2]; BLOCK];
    for _ in 0..3 {
        player.render(&mut out, HostTime::now());
        assert!(out.iter().all(|sample| *sample == [0.0; 2]));
    }
    player.is_muted = false;
    player.render(&mut out, HostTime::now());
    assert_eq!(out[0], [0.5; 2]);
}
