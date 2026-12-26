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

/// The output chosen in System Settings, whichever that is at the moment.
#[derive(Default)]
pub struct SystemOutput {
    is_muted: bool,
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
}

impl AudioDevice for SystemOutput {
    fn start(
        &mut self,
        playout: Playout,
        clock: Arc<AudioClock>,
        events: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError> {
        let lead = Arc::new(AtomicU64::new(0));
        let player = Player {
            playout,
            lead: Arc::clone(&lead),
            is_muted: self.is_muted,
        };
        let Some(device) = Device::default_output() else {
            self.playout = Some(player.playout);
            return Err(AudioError::NoDevice);
        };
        let follow = Follow { clock, lead };
        let watch = Watch::start(device, follow, events);
        match Unit::start(player) {
            Ok(unit) => {
                self.running = Some(Running { watch, unit });
                Ok(())
            }
            Err((player, error)) => {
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
        Some(unit.stop().playout)
    }
}

/// What depends on the device's delays.
struct Follow {
    clock: Arc<AudioClock>,
    lead: Arc<AtomicU64>,
}

impl Follow {
    fn set(&self, delays: hardware::Delays) {
        self.clock.set_delay(delays.whole());
        let lead = (delays.lead() * 1e9) as u64;
        self.lead.store(lead, Ordering::Release);
    }
}

struct Player {
    playout: Playout,
    /// How long before it reaches the hardware the device asks for a sound, in nanoseconds: its
    /// buffer and the safety offset.
    lead: Arc<AtomicU64>,
    is_muted: bool,
}

impl Render for Player {
    fn render(&mut self, out: &mut [[f32; 2]], at_hardware: HostTime) {
        let lead = self.lead.load(Ordering::Acquire);
        let at = HostTime(at_hardware.0.saturating_sub(lead));
        self.playout.fill(out, at);
        if self.is_muted {
            out.fill([0.0; 2]);
        }
    }
}
