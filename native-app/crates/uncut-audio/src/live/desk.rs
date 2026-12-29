use std::collections::VecDeque;
use std::sync::{Arc, TryLockError};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError};
use uncut_core::Timeline;
use uncut_core::sound::Measured;

use super::output::Output;
use super::{Recent, SoundEvent, locked};
use crate::loudness::MomentaryMeter;
use crate::priority::Urgency;
use crate::{BLOCK, Block, DeviceEvent, Feeder, FinishedMix, HostTime, Levels, OpenSound};

/// Blocks mixed before what was cued may play, 100 ms, and at most, 200 ms.
const READY: usize = 10;
const CUED: usize = 20;
/// Blocks of a changed mix that are ready before the next order is followed: enough for the output
/// to go over to it. Otherwise changes that come faster than they are mixed end the sound.
const CHANGED: usize = 3;
/// The ring holds 200 ms and is filled up this often.
const REFILL: Duration = Duration::from_millis(50);
/// While changes keep coming, the next one makes what is mixed ahead worthless: it is 50 ms, filled
/// up more often, and only more than that if there is time to spare, until there was no change for a
/// while.
const AHEAD_OF_CHANGES: usize = 5;
const REFILL_OF_CHANGES: Duration = Duration::from_millis(20);
const CALM: Duration = Duration::from_millis(100);
/// After a pause the output runs on this long, and the files stay open.
const DEVICE_LINGERS: Duration = Duration::from_secs(2);
const FILES_LINGER: Duration = Duration::from_secs(10);
/// Long enough for the output to fade what it plays before it's stopped for good.
const LAST_FADE: Duration = Duration::from_millis(20);
/// Blocks whose levels are kept: those in the ring and those on their way to a wireless speaker.
const LEVELS_KEPT: usize = 100;

pub enum Order {
    Show {
        epoch: u32,
        timeline: Arc<Timeline>,
        measured: Arc<Measured>,
    },
    Cue {
        epoch: u32,
        sample: u64,
    },
    Roll,
    Pause,
    Loudness {
        epoch: u32,
        db: f64,
    },
    Device(DeviceEvent),
    Quit,
}

enum State {
    Paused {
        since: Instant,
        has_open_files: bool,
    },
    Cued {
        from: u64,
        blocks: VecDeque<(u64, Block)>,
        /// `Roll` came before enough was ready.
        is_rolling: bool,
    },
    /// Since the sample it began with.
    Rolling { from: u64 },
}

/// What the mix thread owns.
pub struct Desk {
    mix: FinishedMix,
    loudness: MomentaryMeter,
    feeder: Feeder,
    output: Output,
    state: State,
    changed: Option<Instant>,
    recent: Recent,
    /// Levels from while somebody read `recent`: the sound doesn't wait for that.
    unnoted: Vec<Levels>,
    events: Arc<dyn Fn(SoundEvent) + Send + Sync>,
}

impl Desk {
    pub fn new(
        open: OpenSound,
        feeder: Feeder,
        output: Output,
        recent: Recent,
        events: Arc<dyn Fn(SoundEvent) + Send + Sync>,
    ) -> Self {
        Self {
            mix: FinishedMix::new(open),
            loudness: MomentaryMeter::default(),
            feeder,
            output,
            state: State::Paused {
                since: Instant::now(),
                has_open_files: false,
            },
            changed: None,
            recent,
            unnoted: Vec::new(),
            events,
        }
    }

    pub fn run(mut self, orders: &Receiver<Order>) {
        let mut urgency = Urgency::claim();
        loop {
            let order = self.wait(orders);
            urgency.begin();
            match order.map(|order| self.newest(order, orders)) {
                Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(order) => self.obey(order),
                Err(RecvTimeoutError::Timeout) => self.tidy_up(),
            }
            while (orders.is_empty() || self.is_short()) && self.mix_ahead(urgency.has_spare()) {
                urgency.go_on();
            }
            urgency.rest();
        }
        if self.output.is_running() {
            std::thread::sleep(LAST_FADE);
        }
        self.output.stop();
    }

    fn wait(&self, orders: &Receiver<Order>) -> Result<Order, RecvTimeoutError> {
        let timeout = match self.state {
            State::Rolling { .. } if self.is_changing() => Some(REFILL_OF_CHANGES),
            State::Rolling { .. } => Some(REFILL),
            State::Cued { .. } => None,
            State::Paused { since, .. } if self.output.is_running() => {
                Some(DEVICE_LINGERS.saturating_sub(since.elapsed()))
            }
            State::Paused {
                since,
                has_open_files: true,
            } => Some(FILES_LINGER.saturating_sub(since.elapsed())),
            State::Paused { .. } => None,
        };
        match timeout {
            Some(timeout) => orders.recv_timeout(timeout),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        }
    }

    fn is_changing(&self) -> bool {
        self.changed.is_some_and(|at| at.elapsed() < CALM)
    }

    fn is_short(&self) -> bool {
        matches!(self.state, State::Rolling { .. }) && self.feeder.pushed() < CHANGED
    }

    fn tidy_up(&mut self) {
        let State::Paused {
            since,
            has_open_files,
        } = &mut self.state
        else {
            return;
        };
        if since.elapsed() >= DEVICE_LINGERS && self.output.is_running() {
            self.output.stop();
        }
        if since.elapsed() >= FILES_LINGER && *has_open_files {
            self.mix.close();
            *has_open_files = false;
        }
    }

    /// The order to follow next. Of several edits in a row only the last one is mixed.
    fn newest(&mut self, mut order: Order, orders: &Receiver<Order>) -> Order {
        while matches!(order, Order::Show { .. })
            && let Some(next) = orders.try_iter().next()
        {
            if !matches!(next, Order::Show { .. }) {
                self.obey(order);
            }
            order = next;
        }
        order
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Show {
                epoch,
                timeline,
                measured,
            } => {
                self.go_back(epoch);
                self.mix.set_timeline(timeline, measured);
                if !matches!(self.state, State::Paused { .. }) {
                    self.run_output();
                }
            }
            Order::Loudness { epoch, db } => {
                self.go_back(epoch);
                self.mix.set_loudness_gain(db);
                self.mix.go_back(self.mix.position());
            }
            Order::Cue { epoch, sample } => self.cue(epoch, sample),
            Order::Roll => self.roll(),
            Order::Pause => self.pause(),
            Order::Device(event) => self.follow_device(event),
            Order::Quit => {}
        }
    }

    /// To where the output is now, because what is mixed ahead no longer counts.
    fn go_back(&mut self, epoch: u32) {
        self.feeder.go_on_in(epoch);
        self.changed = Some(Instant::now());
        match &mut self.state {
            State::Rolling { from } => {
                let given_out = self.output.clock().given_out(HostTime::now());
                let here = given_out.map_or(*from, |sample| sample.max(0.0) as u64);
                self.mix.go_back(here);
            }
            State::Cued { from, blocks, .. } => {
                blocks.clear();
                self.mix.go_back(*from);
            }
            State::Paused { .. } => {}
        }
    }

    fn cue(&mut self, epoch: u32, sample: u64) {
        self.feeder.go_on_in(epoch);
        self.mix.seek(sample);
        self.loudness.reset();
        self.state = State::Cued {
            from: sample,
            blocks: VecDeque::with_capacity(CUED),
            is_rolling: false,
        };
        self.run_output();
    }

    fn roll(&mut self) {
        let State::Cued {
            from,
            blocks,
            is_rolling,
        } = &mut self.state
        else {
            return;
        };
        if blocks.len() < READY {
            *is_rolling = true;
            return;
        }
        for (sample, block) in blocks.drain(..) {
            self.feeder.push(sample, &block);
        }
        self.state = State::Rolling { from: *from };
    }

    fn pause(&mut self) {
        self.state = State::Paused {
            since: Instant::now(),
            has_open_files: true,
        };
        self.unnoted.clear();
        locked(&self.recent).clear();
    }

    fn run_output(&mut self) {
        if !self.output.run(self.mix.has_sound()) {
            (self.events)(SoundEvent::Device(DeviceEvent::Lost));
        }
    }

    fn follow_device(&mut self, event: DeviceEvent) {
        if event == DeviceEvent::Lost && self.output.is_running() {
            self.output.go_silent();
        }
        (self.events)(SoundEvent::Device(event));
    }

    /// Mixes the next block if there is a place for it.
    fn mix_ahead(&mut self, has_spare_time: bool) -> bool {
        let has_room = match &self.state {
            State::Rolling { .. } if self.is_changing() && !has_spare_time => {
                self.feeder.room() > 0 && self.feeder.waiting() < AHEAD_OF_CHANGES
            }
            State::Rolling { .. } => self.feeder.room() > 0,
            State::Cued { blocks, .. } => blocks.len() < CUED,
            State::Paused { .. } => false,
        };
        if !has_room {
            return false;
        }
        let sample = self.mix.position();
        let mut block = [[0.0; 2]; BLOCK];
        self.mix.read(&mut block);
        self.hand_over(sample, block);
        self.note_levels(sample, &block);
        for (media, error) in self.mix.take_errors() {
            (self.events)(SoundEvent::Failed(media, error));
        }
        true
    }

    fn hand_over(&mut self, sample: u64, block: Block) {
        match &mut self.state {
            State::Cued {
                from,
                blocks,
                is_rolling,
            } => {
                blocks.push_back((sample, block));
                let is_ready = blocks.len() == READY;
                let (from, is_rolling) = (*from, *is_rolling);
                if is_ready {
                    (self.events)(SoundEvent::Ready(from));
                }
                if is_ready && is_rolling {
                    self.roll();
                }
            }
            _ => {
                self.feeder.push(sample, &block);
            }
        }
    }

    fn note_levels(&mut self, sample: u64, block: &Block) {
        let mut master = self.mix.meters();
        master.momentary_lufs = self.loudness.add(block);
        let levels = Levels {
            sample,
            master,
            tracks: self.mix.levels().clone(),
        };
        self.unnoted.push(levels);
        let mut recent = match self.recent.try_lock() {
            Ok(recent) => recent,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        for levels in self.unnoted.drain(..) {
            while recent
                .back()
                .is_some_and(|last| last.sample >= levels.sample)
            {
                recent.pop_back();
            }
            if recent.len() == LEVELS_KEPT {
                recent.pop_front();
            }
            recent.push_back(levels);
        }
    }
}
