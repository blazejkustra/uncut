//! A `FrameSource` around any `FrameReader`: a thread that keeps the frames around the one shown
//! ready, forwards and backwards, inside the memory all lanes share.

mod shelf;
mod state;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use self::state::{Errand, Order, State};
use crate::pool::{Bell, LanePool, Place, lock};
use crate::{
    Frame, FrameReader, FrameSource, LaneOptions, LaneState, MediaError, MediaTime, Read,
    SourceInfo, Taken, Wake,
};
use uncut_compat::trouble;

/// Lanes for clips that come later keep this many frames ready, lanes on screen more.
const AHEAD_FOR_COMING: usize = 2;

pub type OpenReader = Box<dyn FnMut() -> Result<Box<dyn FrameReader>, MediaError> + Send>;

pub struct Lane {
    info: SourceInfo,
    reference_bytes: u64,
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    /// A frame came, or the lane failed.
    news: Condvar,
    /// Goes up when the read that is going on has become useless.
    interrupts: AtomicU64,
    bell: Arc<Bell>,
    wake: Option<Wake>,
}

impl Lane {
    /// `open` makes the reader, on the lane's thread, and again after the lane was idle or parked.
    /// `frame_bytes` is the size of a frame in memory, as well as it is known before the first.
    pub fn new(
        info: SourceInfo,
        frame_bytes: u64,
        reference_bytes: u64,
        options: LaneOptions,
        pool: &Arc<LanePool>,
        open: OpenReader,
    ) -> Result<Self, MediaError> {
        let LaneOptions {
            first,
            ahead,
            size,
            wake,
        } = options;
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new(info.clone(), frame_bytes, first, ahead, size)),
            news: Condvar::new(),
            interrupts: AtomicU64::new(0),
            bell: Arc::default(),
            wake,
        });
        let worker = Worker {
            shared: Arc::clone(&shared),
            pool: Arc::clone(pool),
            reference_bytes,
            open,
            decoder: None,
        };
        std::thread::Builder::new()
            .name("decode".into())
            .spawn(move || worker.run())
            .map_err(|error| {
                MediaError::Decoder(format!("this Mac is too busy: {}", trouble::reason(&error)))
            })?;
        Ok(Self {
            info,
            reference_bytes,
            shared,
        })
    }
}

impl Shared {
    fn interrupt(&self) {
        self.interrupts.fetch_add(1, Ordering::Relaxed);
        self.bell.ring();
    }

    fn tell(&self, is_missed: bool) {
        self.news.notify_all();
        if is_missed && let Some(wake) = &self.wake {
            wake();
        }
    }
}

impl FrameSource for Lane {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn seek(&self, at: MediaTime) {
        let (evicted, is_ready) = {
            let mut state = lock(&self.shared.state);
            (state.seek(at), state.frame().is_some())
        };
        drop(evicted);
        if is_ready {
            self.shared.bell.ring();
        } else {
            self.shared.interrupt();
        }
    }

    fn take(&self, at: MediaTime) -> Taken {
        let (taken, evicted, has_work) = {
            let mut state = lock(&self.shared.state);
            let (taken, evicted) = state.take(at);
            (taken, evicted, state.has_work())
        };
        drop(evicted);
        if has_work {
            self.shared.bell.ring();
        }
        taken
    }

    fn prefer_size(&self, size: Option<(u32, u32)>) {
        lock(&self.shared.state).prefer_size(size);
    }

    fn set_ahead(&self, frames: usize) {
        let evicted = lock(&self.shared.state).set_ahead(frames);
        drop(evicted);
        self.shared.bell.ring();
    }

    fn park(&self) {
        let evicted = lock(&self.shared.state).park();
        drop(evicted);
        self.shared.interrupt();
    }

    fn state(&self) -> LaneState {
        lock(&self.shared.state).report(self.reference_bytes)
    }

    fn wait(&self, at: MediaTime, limit: Duration) -> Result<Arc<Frame>, MediaError> {
        let deadline = Instant::now() + limit;
        if let Taken::Exact(frame) = self.take_for_wait(at) {
            return Ok(frame);
        }
        let mut state = lock(&self.shared.state);
        loop {
            if let Some(frame) = state.frame() {
                return Ok(frame);
            }
            if let Some(error) = state.error() {
                return Err(error.clone());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(MediaError::Stalled("the decoder"));
            }
            state = self
                .shared
                .news
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Lane {
    /// Reading on from frame to frame stays cheap: only a lane that stands still is told to seek.
    fn take_for_wait(&self, at: MediaTime) -> Taken {
        let is_stopped = {
            let state = lock(&self.shared.state);
            state.error().is_some() || state.report(0).parked
        };
        if is_stopped {
            self.seek(at);
        }
        self.take(at)
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        lock(&self.shared.state).close();
        self.shared.interrupt();
    }
}

struct Worker {
    shared: Arc<Shared>,
    pool: Arc<LanePool>,
    reference_bytes: u64,
    open: OpenReader,
    decoder: Option<Decoder>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.pool.unwish(&self.shared.bell);
    }
}

/// The place comes last, so that it is given back when the reader is gone.
struct Decoder {
    reader: Box<dyn FrameReader>,
    _place: Place,
}

impl Worker {
    fn run(mut self) {
        loop {
            let seen = self.shared.interrupts.load(Ordering::Relaxed);
            self.ask_for_a_share();
            let order = lock(&self.shared.state).next_order();
            match order {
                Order::Quit => return,
                Order::Close => self.close(),
                Order::Rest(limit) => self.shared.bell.wait(limit),
                Order::Read(errand) => self.read(errand, seen),
            }
        }
    }

    fn ask_for_a_share(&self) {
        let wish = lock(&self.shared.state).wish();
        let Some(wish) = wish else {
            return;
        };
        let share = self.pool.wish(&self.shared.bell, wish);
        let evicted = lock(&self.shared.state).set_share(share);
        drop(evicted);
    }

    fn close(&mut self) {
        self.decoder = None;
        self.pool.unwish(&self.shared.bell);
        let evicted = lock(&self.shared.state).closed();
        drop(evicted);
    }

    fn read(&mut self, errand: Errand, seen: u64) {
        match self.has_decoder(errand.is_on_screen) {
            Ok(true) => {}
            Ok(false) => return self.wait_for_room(),
            Err(error) => return self.fail(errand.epoch, error),
        }
        let Some(place) =
            self.pool
                .keep_frame(errand.frame_bytes, errand.is_needed, &self.shared.bell)
        else {
            let can_go_on = lock(&self.shared.state).go_straight();
            if !can_go_on {
                self.wait_for_room();
            }
            return;
        };
        let read = match self.reach(&errand).and_then(|()| self.next(seen)) {
            Ok(read) => read,
            Err(error) => return self.fail(errand.epoch, error),
        };
        let (evicted, is_missed) = {
            let mut state = lock(&self.shared.state);
            let evicted = match read {
                Read::Frame(frame) => state.accept(errand.epoch, frame, place),
                Read::Stopped => Vec::new(),
                Read::End => {
                    state.accept_end(errand.epoch);
                    Vec::new()
                }
            };
            (evicted, state.take_miss())
        };
        drop(evicted);
        self.shared.tell(is_missed);
    }

    fn fail(&mut self, epoch: u64, error: MediaError) {
        self.close();
        let is_missed = {
            let mut state = lock(&self.shared.state);
            state.failed(epoch, error);
            state.take_miss()
        };
        self.shared.tell(is_missed);
    }

    /// Opens the decoder if need be. False when there is no room for one.
    fn has_decoder(&mut self, is_on_screen: bool) -> Result<bool, MediaError> {
        if self.decoder.is_some() {
            return Ok(true);
        }
        let bell = &self.shared.bell;
        let place = self
            .pool
            .open_decoder(self.reference_bytes, is_on_screen, bell);
        let Some(place) = place else {
            return Ok(false);
        };
        let reader = (self.open)()?;
        self.decoder = Some(Decoder {
            reader,
            _place: place,
        });
        lock(&self.shared.state).opened();
        Ok(true)
    }

    /// Brings the decoder to the frame that is asked.
    fn reach(&mut self, errand: &Errand) -> Result<(), MediaError> {
        let Some(decoder) = &mut self.decoder else {
            return Ok(());
        };
        if let Some(size) = errand.new_size {
            decoder.reader.set_size(size);
            lock(&self.shared.state).told_size(size);
        }
        if let Some(at) = errand.start {
            decoder.reader.start_at(at)?;
            lock(&self.shared.state).started(errand.epoch, at);
        }
        Ok(())
    }

    fn next(&mut self, seen: u64) -> Result<Read, MediaError> {
        let Some(decoder) = &mut self.decoder else {
            return Ok(Read::Stopped);
        };
        let interrupts = &self.shared.interrupts;
        let _working = self.pool.work();
        decoder
            .reader
            .next(&|| interrupts.load(Ordering::Relaxed) != seen)
    }

    /// The pool rings when something was given back.
    fn wait_for_room(&mut self) {
        let left = lock(&self.shared.state).idle_time_left();
        if left.is_zero() && self.decoder.is_some() {
            lock(&self.shared.state).sleep();
            return;
        }
        let limit = self.decoder.is_some().then_some(left);
        self.shared.bell.wait(limit);
    }
}
