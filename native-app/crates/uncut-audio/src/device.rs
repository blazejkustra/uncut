use std::sync::Arc;

use crate::{AudioClock, Playout};

/// An output for sound. The engine calls it from its audio thread.
pub trait AudioDevice: Send {
    /// Starts at 48 kHz stereo and sets the clock's delay, now and after every change. After a
    /// failure `stop` gives the playout back.
    fn start(
        &mut self,
        playout: Playout,
        clock: Arc<AudioClock>,
        events: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError>;

    /// Returns when the callback won't run again.
    fn stop(&mut self) -> Option<Playout>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    /// Another device, rate or buffer. The device has already moved over and set the delay.
    Changed,
    /// No output is left. The player goes on with the host clock.
    Lost,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AudioError {
    #[error("there is no sound output")]
    NoDevice,
    #[error("{0}")]
    Device(String),
}
