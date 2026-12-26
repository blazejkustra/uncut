use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};

use crate::{AudioClock, AudioDevice, AudioError, DeviceEvent, HostTime, Playout, RATE};

/// 20 ms.
const PERIOD: usize = RATE as usize / 50;
const PERIOD_SECONDS: f64 = PERIOD as f64 / RATE as f64;
/// After a longer break, such as sleep, it goes on from now.
const LONGEST_BREAK: f64 = 0.1;

/// An output nobody hears, on the host's clock. It keeps the time where there is no sound device
/// or nothing to hear.
#[derive(Debug, Default)]
pub struct SilentDevice {
    running: Option<Running>,
}

#[derive(Debug)]
struct Running {
    stop: Sender<()>,
    thread: JoinHandle<Playout>,
}

impl AudioDevice for SilentDevice {
    fn start(
        &mut self,
        playout: Playout,
        clock: Arc<AudioClock>,
        _events: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError> {
        clock.set_delay(0.0);
        let (stop, stopped) = bounded(0);
        let thread = thread::Builder::new()
            .name("uncut-silent-output".into())
            .spawn(move || play(playout, &stopped))
            .map_err(|error| AudioError::Device(error.to_string()))?;
        self.running = Some(Running { stop, thread });
        Ok(())
    }

    fn stop(&mut self) -> Option<Playout> {
        let Running { stop, thread } = self.running.take()?;
        drop(stop);
        thread.join().ok()
    }
}

fn play(mut playout: Playout, stopped: &Receiver<()>) -> Playout {
    let mut out = [[0.0; 2]; PERIOD];
    let mut at = HostTime::now();
    loop {
        playout.fill(&mut out, at);
        at = at.after(PERIOD_SECONDS);
        let now = HostTime::now();
        if now > at.after(LONGEST_BREAK) {
            at = now;
        }
        let wait = Duration::from_nanos(at.0.saturating_sub(now.0));
        if stopped.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
            return playout;
        }
    }
}
