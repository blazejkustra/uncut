use std::sync::atomic::{AtomicU64, Ordering};

mod cuts;
mod line;

use crate::Cut;

pub(crate) use cuts::Cuts;
pub(crate) use line::{Line, Pen};

const NANOS: f64 = 1e9;

/// Nanoseconds of the clock that never jumps and stops during sleep, the one display links and
/// CoreAudio use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostTime(pub u64);

#[cfg(target_os = "macos")]
const UPTIME: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
#[cfg(not(target_os = "macos"))]
const UPTIME: libc::clockid_t = libc::CLOCK_MONOTONIC;

impl HostTime {
    pub fn now() -> Self {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `time` is a timespec to write to, and the clock exists on every system we run on.
        unsafe { libc::clock_gettime(UPTIME, &raw mut time) };
        Self(time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64)
    }

    pub fn after(self, seconds: f64) -> Self {
        Self(self.0.saturating_add_signed((seconds * NANOS) as i64))
    }
}

/// Which sample leaves the speaker: the master of all other clocks. Read from any thread.
#[derive(Debug, Default)]
pub struct AudioClock {
    /// In nanoseconds.
    delay: AtomicU64,
    pub(crate) cuts: Cuts,
    pub(crate) line: Line,
}

impl AudioClock {
    /// Device latency, stream latency, safety offset and buffer, in seconds. Set by the device.
    /// Counts for the sound given out from now on.
    pub fn set_delay(&self, seconds: f64) {
        let nanos = (seconds.max(0.0) * NANOS) as u64;
        self.delay.store(nanos, Ordering::Release);
    }

    pub fn delay(&self) -> f64 {
        self.delay.load(Ordering::Acquire) as f64 / NANOS
    }

    pub(crate) fn raise(&self, cut: Cut) -> u32 {
        self.cuts.raise(cut)
    }

    /// When a sample that leaves the callback at `at` leaves the speaker.
    pub(crate) fn at_speaker(&self, at: HostTime) -> u64 {
        at.0 + self.delay.load(Ordering::Acquire)
    }

    /// What leaves the speaker at `at`, which may lie up to 100 ms ahead. `None` from a seek, a
    /// pause or a stop until something played after it is heard.
    pub fn heard(&self, at: HostTime) -> Option<Heard> {
        let stretch = self.line.begun_at(at.0)?;
        let is_current = stretch.epoch >= self.cuts.now().silenced;
        is_current.then(|| Heard {
            sample: stretch.sample_at(at.0),
            epoch: stretch.epoch,
        })
    }

    /// The sample the callback has got to at `at`, before the output's delay.
    pub(crate) fn given_out(&self, at: HostTime) -> Option<f64> {
        self.heard(HostTime(self.at_speaker(at)))
            .map(|heard| heard.sample)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// Samples from the project's start.
    pub sample: f64,
    pub epoch: u32,
}
