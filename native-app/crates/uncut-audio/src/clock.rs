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
}

/// Which sample leaves the speaker. Read from any thread.
#[derive(Debug, Default)]
pub struct AudioClock {}

impl AudioClock {
    /// Device latency, stream latency, safety offset and buffer, in seconds. Set by the device.
    pub fn set_delay(&self, _seconds: f64) {}

    /// What leaves the speaker at `at`, which may lie up to 100 ms ahead. `None` while nothing of
    /// the newest epoch has been played.
    pub fn heard(&self, _at: HostTime) -> Option<Heard> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// Samples from the project's start.
    pub sample: f64,
    pub epoch: u32,
}
