//! A device that calls back every 10 ms as urgently as a real one, and keeps what it was given.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle, sleep};
use std::time::Duration;

use uncut_audio::{
    AudioClock, AudioDevice, AudioError, BLOCK, DeviceEvent, HostTime, LiveMix, OpenSound, Playout,
    RATE, SoundEvent, keep_up_with_sound,
};
use uncut_core::Timeline;
use uncut_media::{MediaError, SoundInfo, SoundSource};

pub const PERIOD: Duration = Duration::from_millis(10);
pub const SECONDS: u32 = 600;

/// When a callback gives its sound out, and that sound.
pub type Callback = (HostTime, [f32; BLOCK]);

#[derive(Clone, Default)]
pub struct Heard(Arc<Mutex<Vec<Callback>>>);

impl Heard {
    /// What was given out since the last call.
    pub fn take(&self) -> Vec<Callback> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// Plays a project from its start. Every media is this sound, except `silence`.
pub fn play(timeline: Arc<Timeline>, sound: fn(u64) -> f32) -> (LiveMix, Heard) {
    let heard = Heard::default();
    let given = heard.clone();
    let device = move || {
        Ok(Box::new(Speaker {
            heard: given.clone(),
            running: None,
        }) as Box<dyn AudioDevice>)
    };
    let open: OpenSound = Arc::new(move |media, _| {
        let sound: fn(u64) -> f32 = if media == "silence" { |_| 0.0 } else { sound };
        Ok(Some(Box::new(Made(sound))))
    });
    let failed = |event: SoundEvent| {
        if let SoundEvent::Failed(media, error) = event {
            println!("{media}: {error}");
        }
    };
    let live = LiveMix::new(open, Some(Arc::new(device)), Arc::new(failed));
    live.show(timeline, Arc::default());
    live.cue(0);
    live.roll();
    (live, heard)
}

struct Speaker {
    heard: Heard,
    running: Option<(Arc<AtomicBool>, JoinHandle<Playout>)>,
}

impl AudioDevice for Speaker {
    fn start(
        &mut self,
        mut playout: Playout,
        clock: Arc<AudioClock>,
        _: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError> {
        clock.set_delay(0.0);
        let is_over = Arc::new(AtomicBool::new(false));
        let (stop, heard) = (Arc::clone(&is_over), self.heard.clone());
        let thread = thread::spawn(move || {
            keep_up_with_sound();
            let mut due = HostTime::now();
            while !stop.load(Ordering::Relaxed) {
                let early = due.0.saturating_sub(HostTime::now().0);
                sleep(Duration::from_nanos(early));
                let mut out = [[0.0; 2]; BLOCK];
                playout.fill(&mut out, due);
                let given = due.max(HostTime::now());
                let sound = out.map(|sample| sample[0]);
                heard.0.lock().unwrap().push((given, sound));
                due = due.after(PERIOD.as_secs_f64());
            }
            playout
        });
        self.running = Some((is_over, thread));
        Ok(())
    }

    fn stop(&mut self) -> Option<Playout> {
        let (is_over, thread) = self.running.take()?;
        is_over.store(true, Ordering::Relaxed);
        thread.join().ok()
    }
}

struct Made(fn(u64) -> f32);

impl SoundSource for Made {
    fn info(&self) -> SoundInfo {
        SoundInfo {
            rate: RATE,
            channels: 2,
            samples: u64::from(RATE * SECONDS),
        }
    }

    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
        let (samples, _) = into.as_chunks_mut::<2>();
        for (at, sample) in (at..).zip(samples) {
            *sample = [(self.0)(at); 2];
        }
        Ok(into.len() / 2)
    }
}
