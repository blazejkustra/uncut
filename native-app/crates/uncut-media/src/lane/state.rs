//! What a lane shows, holds and does next. Everything here happens under the lane's lock.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::shelf::{Direction, Entry, Need, Shelf, Window};
use crate::pool::{Place, Wish};
use crate::{Frame, LaneState, MediaError, MediaTime, SourceInfo, Taken};

/// A decoder nobody used for this long is closed.
const IDLE_LIMIT: Duration = Duration::from_secs(10);
/// A step back that is longer than this is a jump, and says nothing about the way.
const LONGEST_STEP: MediaTime = MediaTime::new(1, 1);
const FIRST_RETREAT: f64 = 0.5;

pub(super) struct State {
    info: SourceInfo,
    frame_bytes: u64,
    /// The time to show, with the tolerance.
    at: MediaTime,
    direction: Direction,
    ahead: usize,
    /// How many frames the lane may hold at most.
    share: usize,
    size: Option<(u32, u32)>,
    is_size_new: bool,
    shelf: Shelf,
    /// The frame given out last. It stands in while the next one is on its way.
    shown: Option<Arc<Frame>>,
    has_missed: bool,
    goal: Option<Need>,
    /// The reader's next frame is the one shown at this time. None sends it to the goal.
    cursor: Option<MediaTime>,
    /// How far to go back when nothing can be decoded up to the end.
    retreat: f64,
    /// Frames asked for before it changed are of no use.
    epoch: u64,
    failures: u32,
    error: Option<MediaError>,
    is_parked: bool,
    is_dormant: bool,
    is_open: bool,
    is_over: bool,
    used_at: Instant,
}

/// What the lane's thread does next.
pub(super) enum Order {
    Quit,
    Close,
    Rest(Option<Duration>),
    Read(Errand),
}

pub(super) struct Errand {
    pub epoch: u64,
    pub start: Option<MediaTime>,
    pub new_size: Option<Option<(u32, u32)>>,
    pub is_on_screen: bool,
    /// Nothing can be shown without this frame.
    pub is_needed: bool,
    pub frame_bytes: u64,
}

impl State {
    pub fn new(
        info: SourceInfo,
        frame_bytes: u64,
        first: MediaTime,
        ahead: usize,
        size: Option<(u32, u32)>,
    ) -> Self {
        Self {
            at: first.plus(MediaTime::TOLERANCE),
            size: whole_size(size, info.size),
            info,
            frame_bytes,
            direction: Direction::Forward,
            ahead,
            share: usize::MAX,
            is_size_new: true,
            shelf: Shelf::default(),
            shown: None,
            has_missed: false,
            goal: None,
            cursor: None,
            retreat: FIRST_RETREAT,
            epoch: 0,
            failures: 0,
            error: None,
            is_parked: false,
            is_dormant: false,
            is_open: false,
            is_over: false,
            used_at: Instant::now(),
        }
    }

    pub fn seek(&mut self, at: MediaTime) -> Vec<Entry> {
        self.is_parked = false;
        self.error = None;
        self.failures = 0;
        self.wake_up();
        self.move_to(at);
        let size = self.size;
        let is_ready = self
            .shelf
            .at(self.at)
            .is_some_and(|entry| has_size(&entry.frame, size));
        if is_ready {
            return self.prune();
        }
        self.keep_showing_only_what_covers();
        self.forget_reading();
        self.shelf.clear()
    }

    /// After a jump the picture from before it isn't a stand-in, unless it is the same one in
    /// another size.
    fn keep_showing_only_what_covers(&mut self) {
        let at = self.at;
        if let Some(entry) = self.shelf.at(at) {
            self.shown = Some(Arc::clone(&entry.frame));
        }
        self.shown = self
            .shown
            .take()
            .filter(|frame| frame.start <= at && at < frame.end);
    }

    fn forget_reading(&mut self) {
        self.epoch += 1;
        self.goal = None;
        self.cursor = None;
    }

    pub fn take(&mut self, at: MediaTime) -> (Taken, Vec<Entry>) {
        if at.plus(MediaTime::TOLERANCE) != self.at {
            self.wake_up();
            self.move_to(at);
        }
        let taken = match self.frame() {
            Some(frame) => {
                self.shown = Some(Arc::clone(&frame));
                Taken::Exact(frame)
            }
            None => self.stand_in(),
        };
        self.has_missed = !matches!(taken, Taken::Exact(_));
        (taken, self.prune())
    }

    fn stand_in(&self) -> Taken {
        let earlier = self.shelf.before(self.at).map(|entry| &entry.frame);
        let shown = self.shown.as_ref().filter(|frame| frame.start <= self.at);
        match earlier.or(shown) {
            Some(frame) => Taken::Earlier(Arc::clone(frame)),
            None => Taken::Nothing,
        }
    }

    pub fn frame(&self) -> Option<Arc<Frame>> {
        self.shelf.at(self.at).map(|entry| Arc::clone(&entry.frame))
    }

    fn move_to(&mut self, at: MediaTime) {
        let at = at.plus(MediaTime::TOLERANCE);
        if at < self.at && self.at.minus(at) < LONGEST_STEP {
            self.direction = Direction::Backward;
        } else if at != self.at {
            self.direction = Direction::Forward;
        }
        self.at = at;
        self.retreat = FIRST_RETREAT;
        let is_on_the_way = self.direction == Direction::Backward
            && self
                .goal
                .is_some_and(|goal| goal.from <= at && at <= goal.to);
        if !is_on_the_way && self.shelf.at(at).is_none() {
            self.goal = None;
        }
    }

    fn wake_up(&mut self) {
        self.is_dormant = false;
        self.used_at = Instant::now();
    }

    pub fn park(&mut self) -> Vec<Entry> {
        self.is_parked = true;
        self.shown = None;
        self.forget_reading();
        self.shelf.clear()
    }

    pub fn prefer_size(&mut self, size: Option<(u32, u32)>) {
        self.size = whole_size(size, self.info.size);
        self.is_size_new = true;
    }

    pub fn set_ahead(&mut self, ahead: usize) -> Vec<Entry> {
        self.ahead = ahead;
        self.prune()
    }

    /// What an open lane would hold with all the memory for itself.
    pub fn wish(&self) -> Option<Wish> {
        let window = Window {
            most: usize::MAX,
            ..self.window()
        };
        self.is_open.then(|| Wish {
            frames: window.frames(),
            frame_bytes: self.frame_bytes,
        })
    }

    pub fn set_share(&mut self, share: usize) -> Vec<Entry> {
        self.share = share;
        self.prune()
    }

    pub fn close(&mut self) {
        self.is_over = true;
    }

    pub fn has_work(&self) -> bool {
        self.goal.is_some() || self.shelf.missing(self.at, &self.window()).is_some()
    }

    fn prune(&mut self) -> Vec<Entry> {
        let window = self.window();
        self.shelf.prune(self.at, &window)
    }

    fn window(&self) -> Window {
        Window {
            direction: self.direction,
            ahead: self.ahead,
            frame_bytes: self.frame_bytes,
            frame: self.info.rate.picture(),
            first: self.info.first,
            most: self.share,
        }
    }

    pub fn next_order(&mut self) -> Order {
        if self.is_over {
            return Order::Quit;
        }
        if self.is_parked || self.is_dormant || self.error.is_some() {
            return if self.is_open {
                Order::Close
            } else {
                Order::Rest(None)
            };
        }
        if self.goal.is_none_or(|goal| self.is_reached(goal)) {
            match self.shelf.missing(self.at, &self.window()) {
                Some(need) => self.aim(need),
                None => {
                    self.goal = None;
                    return self.rest();
                }
            }
        }
        let from = self.goal.map(|goal| goal.from);
        Order::Read(Errand {
            epoch: self.epoch,
            start: from.filter(|_| self.cursor.is_none()),
            new_size: self.is_size_new.then_some(self.size),
            is_on_screen: self.is_on_screen(),
            is_needed: self.goal.is_some_and(|goal| self.is_needed(goal)),
            frame_bytes: self.frame_bytes,
        })
    }

    /// A reader whose next frame is the one at the start of the goal reads on.
    fn aim(&mut self, goal: Need) {
        let picture = self.info.rate.picture();
        self.cursor = self
            .cursor
            .filter(|cursor| *cursor <= goal.from && goal.from < cursor.plus(picture));
        self.goal = Some(goal);
    }

    fn is_needed(&self, goal: Need) -> bool {
        let is_batch = goal.from != goal.to && goal.to < MediaTime::FOREVER;
        self.shelf.at(self.at).is_none() && !is_batch
    }

    /// Without room for the frames on the way back, the one to show has to do. Returns whether
    /// that helps.
    pub fn go_straight(&mut self) -> bool {
        let is_missing = self.shelf.at(self.at).is_none();
        if is_missing {
            self.aim(Need {
                from: self.at,
                to: self.at,
            });
        }
        is_missing
    }

    fn is_on_screen(&self) -> bool {
        self.ahead > super::AHEAD_FOR_COMING
    }

    fn is_reached(&self, goal: Need) -> bool {
        self.cursor.is_some_and(|cursor| cursor > goal.to)
    }

    fn rest(&mut self) -> Order {
        if !self.is_open {
            return Order::Rest(None);
        }
        let left = self.idle_time_left();
        if left > Duration::ZERO {
            return Order::Rest(Some(left));
        }
        self.is_dormant = true;
        Order::Close
    }

    pub fn idle_time_left(&self) -> Duration {
        IDLE_LIMIT.saturating_sub(self.used_at.elapsed())
    }

    pub fn sleep(&mut self) {
        self.is_dormant = true;
    }

    pub fn opened(&mut self) {
        self.is_open = true;
    }

    /// The decoder is gone. A lane nobody uses keeps only the frame it shows.
    pub fn closed(&mut self) -> Vec<Entry> {
        self.is_open = false;
        self.cursor = None;
        self.goal = None;
        self.is_size_new = true;
        if !self.is_dormant {
            return Vec::new();
        }
        let window = Window {
            direction: Direction::Forward,
            ahead: 1,
            ..self.window()
        };
        self.shelf.prune(self.at, &window)
    }

    pub fn told_size(&mut self, size: Option<(u32, u32)>) {
        self.is_size_new = size != self.size;
    }

    pub fn started(&mut self, epoch: u64, at: MediaTime) {
        if epoch == self.epoch {
            self.cursor = Some(at);
        }
    }

    /// Puts a frame on the shelf and returns what has to go.
    pub fn accept(&mut self, epoch: u64, frame: Frame, place: Place) -> Vec<Entry> {
        self.failures = 0;
        let Some(cursor) = self.cursor.filter(|_| epoch == self.epoch) else {
            return Vec::new();
        };
        self.frame_bytes = frame.bytes();
        let from = if frame.start <= self.info.first {
            MediaTime::EARLIEST
        } else if frame.start <= cursor || self.shelf.extend(cursor, frame.start) {
            frame.start
        } else {
            cursor
        };
        self.cursor = Some(frame.end);
        let extra = self.shelf.insert(Entry {
            from,
            until: frame.end,
            frame: Arc::new(frame),
            _place: place,
        });
        let mut evicted = self.prune();
        evicted.extend(extra);
        evicted
    }

    /// The frame before the end lasts for ever. Without one the lane looks further back.
    pub fn accept_end(&mut self, epoch: u64) {
        let Some(cursor) = self.cursor.filter(|_| epoch == self.epoch) else {
            return;
        };
        self.goal = None;
        self.cursor = None;
        if self.shelf.extend(cursor, MediaTime::FOREVER) {
            return;
        }
        let end = self.at.min(self.info.end);
        let from = end.minus(MediaTime::from_seconds(self.retreat));
        if from < self.info.first && self.retreat > FIRST_RETREAT {
            self.error = Some(MediaError::unreadable("none of its pictures can be read"));
        }
        self.retreat *= 8.0;
        self.goal = Some(Need {
            from: from.max(self.info.first),
            to: MediaTime::FOREVER,
        });
    }

    /// The first failure may be the decoder's, and a new one is tried. The second is the file's.
    pub fn failed(&mut self, epoch: u64, error: MediaError) {
        if epoch != self.epoch {
            return;
        }
        self.failures += 1;
        let is_final = matches!(
            error,
            MediaError::Unsupported(_) | MediaError::MissingTool(_) | MediaError::NotFound(_)
        );
        if is_final || self.failures > 1 {
            self.error = Some(error);
        }
    }

    /// Whether somebody waits for what is there now.
    pub fn take_miss(&mut self) -> bool {
        let is_answered = self.error.is_some() || self.shelf.at(self.at).is_some();
        is_answered && std::mem::take(&mut self.has_missed)
    }

    pub fn error(&self) -> Option<&MediaError> {
        self.error.as_ref()
    }

    pub fn report(&self, reference_bytes: u64) -> LaneState {
        LaneState {
            ready: self.shelf.len(),
            reference_bytes: if self.is_open { reference_bytes } else { 0 },
            parked: self.is_parked || self.is_dormant,
            error: self.error.clone(),
        }
    }
}

fn has_size(frame: &Frame, size: Option<(u32, u32)>) -> bool {
    frame.size == size.unwrap_or(frame.source_size)
}

/// Even sides, as 4:2:0 needs them, and never more than the source has.
fn whole_size(size: Option<(u32, u32)>, source: (u32, u32)) -> Option<(u32, u32)> {
    let (width, height) = size?;
    let even = |side: u32| (side / 2 * 2).max(2);
    let is_smaller = width < source.0 || height < source.1;
    is_smaller.then(|| (even(width.min(source.0)), even(height.min(source.1))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Colour, Rate, Rotation};

    #[test]
    fn an_idle_decoder_closes_after_ten_seconds_and_a_new_time_wakes_it() {
        let mut state = State::new(info(1), 100, MediaTime::ZERO, 1, None);
        state.opened();
        assert!(matches!(state.next_order(), Order::Read(_)));
        state.started(0, MediaTime::ZERO);
        let (frame, place) = still(0);
        assert!(state.accept(0, frame, place).is_empty());
        assert!(matches!(state.next_order(), Order::Rest(Some(_))));
        state.used_at -= IDLE_LIMIT;
        assert!(matches!(state.next_order(), Order::Close));
        assert!(state.closed().is_empty());
        assert!(matches!(state.next_order(), Order::Rest(None)));
        assert!(state.report(1).parked);
        let (taken, _) = state.take(MediaTime::ZERO);
        assert!(matches!(taken, Taken::Exact(_)));
        assert!(state.report(1).parked);
        state.take(MediaTime::new(1, 60));
        assert!(!state.report(1).parked);
    }

    #[test]
    fn a_reader_that_is_asked_for_its_next_frame_reads_on() {
        let mut state = State::new(info(300), 100, MediaTime::ZERO, 1, None);
        state.opened();
        assert!(matches!(state.next_order(), Order::Read(_)));
        state.started(0, MediaTime::ZERO);
        let (frame, place) = still(0);
        state.accept(0, frame, place);
        state.take(MediaTime::new(1, 30));
        let Order::Read(errand) = state.next_order() else {
            panic!("the next frame is missing");
        };
        assert_eq!(errand.start, None);
        let (frame, place) = still(4);
        state.accept(0, frame, place);
        assert!(
            state
                .frame()
                .is_some_and(|frame| frame.start == MediaTime::ZERO)
        );
        state.take(MediaTime::new(9, 30));
        let Order::Read(errand) = state.next_order() else {
            panic!("a frame further on is missing");
        };
        assert!(errand.start.is_some());
    }

    #[test]
    fn a_frame_that_lost_its_room_does_not_send_the_reader_to_the_end() {
        let mut state = State::new(info(300), 100, MediaTime::ZERO, 6, None);
        state.opened();
        assert!(matches!(state.next_order(), Order::Read(_)));
        state.started(0, MediaTime::ZERO);
        for number in 0..2 {
            let (frame, place) = still(number);
            state.accept(0, frame, place);
            assert!(matches!(state.next_order(), Order::Read(_)));
        }
        let (frame, place) = still(2);
        state.accept(0, frame, place);
        assert_eq!(state.set_share(2).len(), 1);
        assert!(matches!(state.next_order(), Order::Rest(Some(_))));
    }

    fn info(frames: u64) -> SourceInfo {
        SourceInfo {
            size: (64, 64),
            rotation: Rotation::None,
            colour: Colour::default(),
            mastering_peak: None,
            rate: Rate { num: 30, den: 1 },
            first: MediaTime::ZERO,
            end: MediaTime::new(frames as i64, 30),
            frames,
        }
    }

    fn still(number: i64) -> (Frame, Place) {
        let frame = Frame {
            start: MediaTime::new(number, 30),
            end: MediaTime::new(number + 1, 30),
            size: (64, 64),
            source_size: (64, 64),
            rotation: Rotation::None,
            layout: crate::PixelLayout::Rgba8,
            colour: Colour::SRGB,
            mastering_peak: None,
            alpha: crate::Alpha::Opaque,
            pixels: crate::Pixels::Memory(Vec::new()),
        };
        let pool = crate::LanePool::shared();
        (frame, pool.keep_frame(0, true, &Arc::default()).unwrap())
    }
}
