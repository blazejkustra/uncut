//! The mix on the Mac's sound output.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use uncut_audio::{AudioClock, AudioDevice, AudioError, DeviceEvent, HostTime, Playout};

mod hardware;
mod listeners;
#[cfg(test)]
mod tests;
mod unit;
mod watch;

use hardware::Device;
use unit::{Render, Unit};
use watch::Watch;

/// Gets every piece of the mix together with when its first sample leaves the speaker. Called on
/// the sound thread.
pub type Listener = Box<dyn FnMut(&[[f32; 2]], HostTime) + Send>;

/// The output chosen in System Settings, whichever that is at the moment.
#[derive(Default)]
pub struct SystemOutput {
    is_muted: bool,
    listener: Option<Listener>,
    running: Option<Running>,
    /// Left from a start that failed.
    playout: Option<Playout>,
}

struct Running {
    /// Ends before the unit does.
    watch: Watch,
    unit: Unit<Player>,
}

impl SystemOutput {
    /// Plays in time and gives silence to the device.
    pub fn muted() -> Self {
        Self {
            is_muted: true,
            ..Self::default()
        }
    }

    /// Muted, and somebody hears what would have sounded. For measurements.
    pub fn for_a_listener(listener: Listener) -> Self {
        Self {
            listener: Some(listener),
            ..Self::muted()
        }
    }
}

impl AudioDevice for SystemOutput {
    fn start(
        &mut self,
        playout: Playout,
        clock: Arc<AudioClock>,
        events: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError> {
        let Some(device) = Device::default_output() else {
            self.playout = Some(playout);
            return Err(AudioError::NoDevice);
        };
        let way = Arc::new(Way::default());
        let player = Player {
            playout,
            way: Arc::clone(&way),
            is_muted: self.is_muted,
            listener: self.listener.take(),
        };
        let follow = Follow { clock, way };
        let watch = Watch::start(device, follow, events);
        match Unit::start(player) {
            Ok(unit) => {
                self.running = Some(Running { watch, unit });
                Ok(())
            }
            Err((player, error)) => {
                self.listener = player.listener;
                self.playout = Some(player.playout);
                Err(error)
            }
        }
    }

    fn stop(&mut self) -> Option<Playout> {
        let Some(Running { watch, unit }) = self.running.take() else {
            return self.playout.take();
        };
        drop(watch);
        let player = unit.stop();
        self.listener = player.listener;
        Some(player.playout)
    }
}

/// What depends on the device's delays.
struct Follow {
    clock: Arc<AudioClock>,
    way: Arc<Way>,
}

/// How long a sound takes, in nanoseconds.
#[derive(Default)]
struct Way {
    /// From the callback to the hardware: the buffer and the safety offset.
    lead: AtomicU64,
    /// From there to the speaker.
    rest: AtomicU64,
}

impl Follow {
    fn set(&self, delays: hardware::Delays) {
        self.clock.set_delay(delays.whole());
        let nanos = |seconds: f64| (seconds * 1e9) as u64;
        self.way.lead.store(nanos(delays.lead()), Ordering::Release);
        let rest = nanos(delays.whole() - delays.lead());
        self.way.rest.store(rest, Ordering::Release);
    }
}

struct Player {
    playout: Playout,
    way: Arc<Way>,
    is_muted: bool,
    listener: Option<Listener>,
}

impl Render for Player {
    fn render(&mut self, out: &mut [[f32; 2]], at_hardware: HostTime) {
        let lead = self.way.lead.load(Ordering::Acquire);
        let at = HostTime(at_hardware.0.saturating_sub(lead));
        self.playout.fill(out, at);
        if let Some(listener) = &mut self.listener {
            let rest = self.way.rest.load(Ordering::Acquire);
            listener(out, HostTime(at_hardware.0 + rest));
        }
        if self.is_muted {
            out.fill([0.0; 2]);
        }
    }
}
