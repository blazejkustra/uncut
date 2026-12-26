use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use super::PlayerStats;

/// What the player's threads have counted, readable from any other.
#[derive(Debug, Default)]
pub struct Counters {
    drawn: AtomicU64,
    skipped: AtomicU64,
    late: AtomicU64,
    stalled: AtomicU64,
    slowest: AtomicU64,
    lanes: AtomicU32,
}

impl Counters {
    pub fn add_drawn(&self) {
        self.drawn.fetch_add(1, Ordering::Relaxed);
    }

    pub fn add_skipped(&self, frames: u64) {
        self.skipped.fetch_add(frames, Ordering::Relaxed);
    }

    pub fn add_late(&self) {
        self.late.fetch_add(1, Ordering::Relaxed);
    }

    pub fn add_stalled(&self, nanos: u64) {
        self.stalled.fetch_add(nanos, Ordering::Relaxed);
    }

    pub fn note_gap(&self, nanos: u64) {
        self.slowest.fetch_max(nanos, Ordering::Relaxed);
    }

    pub fn set_lanes(&self, lanes: usize) {
        self.lanes.store(lanes as u32, Ordering::Relaxed);
    }

    pub fn read(&self) -> PlayerStats {
        PlayerStats {
            drawn: self.drawn.load(Ordering::Relaxed),
            skipped: self.skipped.load(Ordering::Relaxed),
            late: self.late.load(Ordering::Relaxed),
            stalled: Duration::from_nanos(self.stalled.load(Ordering::Relaxed)),
            slowest: Duration::from_nanos(self.slowest.load(Ordering::Relaxed)),
            lanes: self.lanes.load(Ordering::Relaxed),
            ..PlayerStats::default()
        }
    }
}
