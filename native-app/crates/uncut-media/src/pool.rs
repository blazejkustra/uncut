//! The memory and the decoders all lanes of the process share.

use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};

const MEGABYTE: u64 = 1024 * 1024;
const WORKING_LANES: usize = 6;

/// How much the lanes may hold together.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PoolLimits {
    /// Decoders open at once.
    pub decoders: usize,
    pub frame_bytes: u64,
    pub reference_bytes: u64,
}

impl Default for PoolLimits {
    fn default() -> Self {
        Self {
            decoders: 16,
            frame_bytes: 320 * MEGABYTE,
            reference_bytes: 400 * MEGABYTE,
        }
    }
}

/// What the lanes hold now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolUse {
    pub decoders: usize,
    /// Decoded frames on the shelves of the lanes.
    pub frame_bytes: u64,
    /// The estimate of what the open decoders hold besides those.
    pub reference_bytes: u64,
}

/// Lanes ask here before they open a decoder and before they decode ahead. One that is refused is
/// woken when something was given back.
pub struct LanePool {
    limits: PoolLimits,
    state: Mutex<PoolState>,
    working: Mutex<usize>,
    work_done: Condvar,
}

#[derive(Default)]
struct PoolState {
    used: PoolUse,
    waiting: Vec<Arc<Bell>>,
}

impl LanePool {
    pub(crate) fn new(limits: PoolLimits) -> Arc<Self> {
        Arc::new(Self {
            limits,
            state: Mutex::default(),
            working: Mutex::new(0),
            work_done: Condvar::new(),
        })
    }

    /// The one of this process. Decoders of every kind share it.
    pub fn shared() -> Arc<Self> {
        static SHARED: LazyLock<Arc<LanePool>> =
            LazyLock::new(|| LanePool::new(PoolLimits::default()));
        Arc::clone(&SHARED)
    }

    pub fn used(&self) -> PoolUse {
        lock(&self.state).used
    }

    /// Room for a decoder. A lane on screen gets it although the references are over their limit.
    pub(crate) fn open_decoder(
        self: &Arc<Self>,
        reference_bytes: u64,
        is_on_screen: bool,
        bell: &Arc<Bell>,
    ) -> Option<Place> {
        let mut state = lock(&self.state);
        let used = &mut state.used;
        let fits = used.reference_bytes + reference_bytes <= self.limits.reference_bytes
            || used.decoders == 0;
        if used.decoders >= self.limits.decoders || !(fits || is_on_screen) {
            state.wait(bell);
            return None;
        }
        used.decoders += 1;
        used.reference_bytes += reference_bytes;
        Some(self.place(PoolUse {
            decoders: 1,
            reference_bytes,
            frame_bytes: 0,
        }))
    }

    /// Room for a frame. The one a lane needs to show anything is always granted.
    pub(crate) fn keep_frame(
        self: &Arc<Self>,
        frame_bytes: u64,
        is_needed: bool,
        bell: &Arc<Bell>,
    ) -> Option<Place> {
        let mut state = lock(&self.state);
        if !is_needed && state.used.frame_bytes + frame_bytes > self.limits.frame_bytes {
            state.wait(bell);
            return None;
        }
        state.used.frame_bytes += frame_bytes;
        Some(self.place(PoolUse {
            frame_bytes,
            ..PoolUse::default()
        }))
    }

    /// Waits for one of the few places at work.
    pub(crate) fn work(&self) -> Working<'_> {
        let working = lock(&self.working);
        let mut working = self
            .work_done
            .wait_while(working, |working| *working >= WORKING_LANES)
            .unwrap_or_else(PoisonError::into_inner);
        *working += 1;
        Working(self)
    }

    fn place(self: &Arc<Self>, share: PoolUse) -> Place {
        Place {
            pool: Arc::clone(self),
            share,
        }
    }
}

impl PoolState {
    fn wait(&mut self, bell: &Arc<Bell>) {
        if !self.waiting.iter().any(|known| Arc::ptr_eq(known, bell)) {
            self.waiting.push(Arc::clone(bell));
        }
    }
}

/// A share of the pool. Dropping it gives it back.
pub(crate) struct Place {
    pool: Arc<LanePool>,
    share: PoolUse,
}

impl Drop for Place {
    fn drop(&mut self) {
        let waiting = {
            let mut state = lock(&self.pool.state);
            state.used.decoders -= self.share.decoders;
            state.used.frame_bytes -= self.share.frame_bytes;
            state.used.reference_bytes -= self.share.reference_bytes;
            std::mem::take(&mut state.waiting)
        };
        for bell in waiting {
            bell.ring();
        }
    }
}

pub(crate) struct Working<'a>(&'a LanePool);

impl Drop for Working<'_> {
    fn drop(&mut self) {
        *lock(&self.0.working) -= 1;
        self.0.work_done.notify_one();
    }
}

/// Wakes the thread of one lane. A ring before the wait isn't lost. Its lock is held for nothing
/// else, so it can be rung from anywhere.
#[derive(Default)]
pub(crate) struct Bell {
    rung: Mutex<bool>,
    heard: Condvar,
}

impl Bell {
    pub fn ring(&self) {
        *lock(&self.rung) = true;
        self.heard.notify_one();
    }

    /// Returns after a ring, or when the time is up. No limit means for ever.
    pub fn wait(&self, limit: Option<std::time::Duration>) {
        let rung = lock(&self.rung);
        let is_silent = |rung: &mut bool| !*rung;
        let mut rung = match limit {
            None => self
                .heard
                .wait_while(rung, is_silent)
                .unwrap_or_else(PoisonError::into_inner),
            Some(limit) => {
                self.heard
                    .wait_timeout_while(rung, limit, is_silent)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
        };
        *rung = false;
    }
}

/// A lock that a panic elsewhere doesn't spoil: what it guards is whole after every statement.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn pool() -> Arc<LanePool> {
        LanePool::new(PoolLimits {
            decoders: 3,
            frame_bytes: 100,
            reference_bytes: 100,
        })
    }

    #[test]
    fn a_lane_that_does_not_fit_waits_but_never_one_on_screen() {
        let (pool, bell) = (pool(), Arc::new(Bell::default()));
        let first = pool.open_decoder(80, false, &bell).unwrap();
        assert!(pool.open_decoder(30, false, &bell).is_none());
        let _on_screen = pool.open_decoder(30, true, &bell).unwrap();
        assert_eq!(pool.used().reference_bytes, 110);
        drop(first);
        bell.wait(Some(Duration::ZERO));
        assert!(pool.open_decoder(30, false, &bell).is_some());
    }

    #[test]
    fn there_are_never_more_decoders_than_allowed() {
        let (pool, bell) = (pool(), Arc::new(Bell::default()));
        let _open: Vec<_> = (0..3)
            .map(|_| pool.open_decoder(0, true, &bell).unwrap())
            .collect();
        assert!(pool.open_decoder(0, true, &bell).is_none());
    }

    #[test]
    fn a_giant_decoder_still_opens_alone() {
        let (pool, bell) = (pool(), Arc::new(Bell::default()));
        let giant = pool.open_decoder(500, false, &bell);
        assert!(giant.is_some());
        assert!(pool.open_decoder(1, false, &bell).is_none());
    }

    #[test]
    fn frames_ahead_stop_at_the_limit_and_needed_ones_do_not() {
        let (pool, bell) = (pool(), Arc::new(Bell::default()));
        let held = pool.keep_frame(90, false, &bell).unwrap();
        assert!(pool.keep_frame(20, false, &bell).is_none());
        assert!(pool.keep_frame(20, true, &bell).is_some());
        let started = std::time::Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| drop(held));
            bell.wait(Some(Duration::from_secs(5)));
        });
        assert!(started.elapsed() < Duration::from_secs(4));
        assert_eq!(pool.used(), PoolUse::default());
    }
}
