use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};

use crate::RATE;

/// How many unbroken stretches of sound are remembered. A sound may be on its way to a wireless
/// speaker for a quarter of a second.
const KEPT: usize = 8;
/// How far past the last callback a stretch is drawn on, in nanoseconds.
const DRAWN_ON: u64 = 100_000_000;
/// A callback this far from where the last one ended begins a new stretch, in nanoseconds.
const BREAK: u64 = 5_000_000;
const NANOS: f64 = 1e9;

/// Sound that leaves the speaker without a gap. Times are those at the speaker, in nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stretch {
    pub epoch: u32,
    pub from: u64,
    /// The end of what the callback has given out.
    pub until: u64,
    /// A sample of the project, and when it is heard.
    sample: f64,
    at: u64,
    has_ended: bool,
}

impl Stretch {
    pub fn sample_at(&self, time: u64) -> f64 {
        let drawn_on = if self.has_ended { 0 } else { DRAWN_ON };
        let time = time.min(self.until + drawn_on);
        self.sample + (time as f64 - self.at as f64) / NANOS * f64::from(RATE)
    }
}

fn nanos(samples: usize) -> u64 {
    (samples as f64 / f64::from(RATE) * NANOS).round() as u64
}

#[derive(Debug, Default)]
struct Slot {
    epoch: AtomicU32,
    from: AtomicU64,
    until: AtomicU64,
    sample: AtomicU64,
    at: AtomicU64,
    has_ended: AtomicBool,
}

impl Slot {
    fn store(&self, stretch: &Stretch) {
        let sample = stretch.sample.to_bits();
        self.epoch.store(stretch.epoch, Ordering::Relaxed);
        self.from.store(stretch.from, Ordering::Relaxed);
        self.until.store(stretch.until, Ordering::Relaxed);
        self.sample.store(sample, Ordering::Relaxed);
        self.at.store(stretch.at, Ordering::Relaxed);
        self.has_ended.store(stretch.has_ended, Ordering::Relaxed);
    }

    fn load(&self) -> Stretch {
        Stretch {
            epoch: self.epoch.load(Ordering::Relaxed),
            from: self.from.load(Ordering::Relaxed),
            until: self.until.load(Ordering::Relaxed),
            sample: f64::from_bits(self.sample.load(Ordering::Relaxed)),
            at: self.at.load(Ordering::Relaxed),
            has_ended: self.has_ended.load(Ordering::Relaxed),
        }
    }
}

/// The last stretches, written by the callback without waiting for those who read them.
#[derive(Debug, Default)]
pub struct Line {
    /// Odd while a stretch is written.
    version: AtomicU64,
    /// How many stretches there have been.
    count: AtomicU64,
    slots: [Slot; KEPT],
}

impl Line {
    fn write(&self, number: u64, stretch: &Stretch) {
        let version = self.version.load(Ordering::Relaxed);
        self.version.store(version + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.slots[number as usize % KEPT].store(stretch);
        self.count.store(number + 1, Ordering::Relaxed);
        self.version.store(version + 2, Ordering::Release);
    }

    /// The newest stretch that has begun at a time.
    pub fn begun_at(&self, time: u64) -> Option<Stretch> {
        loop {
            let version = self.version.load(Ordering::Acquire);
            let found = self.newest_first().find(|stretch| stretch.from <= time);
            fence(Ordering::Acquire);
            if version.is_multiple_of(2) && self.version.load(Ordering::Relaxed) == version {
                return found;
            }
            std::hint::spin_loop();
        }
    }

    fn newest_first(&self) -> impl Iterator<Item = Stretch> + '_ {
        let count = self.count.load(Ordering::Relaxed);
        let oldest = count.saturating_sub(KEPT as u64);
        let numbers = (oldest..count).rev();
        numbers.map(|number| self.slots[number as usize % KEPT].load())
    }
}

/// The callback's side of a line.
#[derive(Debug, Default)]
pub struct Pen {
    number: u64,
    current: Option<Stretch>,
}

impl Pen {
    /// `count` samples of the project from `sample` on are heard from `at` on.
    pub fn play(&mut self, line: &Line, epoch: u32, sample: f64, at: u64, count: usize) {
        let from = match self.current {
            Some(current) if goes_on(&current, sample, at) => current.from,
            _ => {
                self.stop(line);
                at
            }
        };
        let stretch = Stretch {
            epoch,
            from,
            until: at + nanos(count),
            sample,
            at,
            has_ended: false,
        };
        line.write(self.number, &stretch);
        self.current = Some(stretch);
    }

    pub fn stop(&mut self, line: &Line) {
        if let Some(mut last) = self.current.take() {
            last.has_ended = true;
            line.write(self.number, &last);
            self.number += 1;
        }
    }
}

fn goes_on(current: &Stretch, sample: f64, at: u64) -> bool {
    let is_in_time = current.until.abs_diff(at) < BREAK;
    let due = current.sample_at(current.until);
    is_in_time && (due - sample).abs() < 2.0
}
