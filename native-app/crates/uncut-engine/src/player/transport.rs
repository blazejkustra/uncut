//! Where playback is. It owns the sound, whose clock is the master, and answers for any moment
//! which frame is due.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use uncut_audio::{AudioClock, HostTime, Levels, LiveMix, RATE};
use uncut_core::{DuckCurve, Timeline};
use uncut_model::Id;

use super::Position;

/// Playback starts by then, ready or not.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// The frames a program plays over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub fps: f64,
    /// The last frame, where playback stops.
    pub last: f64,
    /// The farthest the playhead goes.
    pub end: f64,
}

impl Extent {
    pub const NOTHING: Self = Self {
        fps: 30.0,
        last: 0.0,
        end: 0.0,
    };
    /// Of a file that isn't open yet.
    pub const UNKNOWN: Self = Self {
        fps: 30.0,
        last: f64::INFINITY,
        end: f64::INFINITY,
    };

    pub fn of(timeline: &Timeline) -> Self {
        let project = timeline.project();
        let is_empty = project.tracks.iter().all(|track| track.items.is_empty());
        let end = if is_empty {
            0.0
        } else {
            timeline.layout().duration
        };
        Self {
            fps: project.canvas.fps,
            last: end.max(1.0) - 1.0,
            end,
        }
    }

    fn farthest(&self) -> f64 {
        self.last.max(self.end)
    }

    fn whole(&self, frame: f64) -> f64 {
        frame.round().clamp(0.0, self.farthest())
    }

    fn samples_per_frame(&self) -> f64 {
        f64::from(RATE) / self.fps
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Nothing,
    Timeline,
    Source,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Still,
    /// Play was asked for at the normal rate, and what is still missing.
    Cued {
        since: Instant,
        has_sound: bool,
        has_pictures: bool,
    },
    /// Follows the sound.
    Rolling,
    /// Any other rate, silent, on the host's clock.
    Shuttling {
        since: HostTime,
        rate: f64,
    },
}

#[derive(Clone, Copy, Debug)]
struct State {
    kind: Kind,
    extent: Extent,
    motion: Motion,
    /// Where it stands, or where the motion began.
    frame: f64,
    skimmed: Option<f64>,
    /// While the playhead is dragged: the rate to go on with, 0 for none.
    scrubbing: Option<f64>,
    /// Goes up whenever another frame than the next is due.
    jumps: u64,
    /// Goes up whenever somebody changed something.
    changes: u64,
    /// Goes up with every program and every revision.
    program: u64,
    /// The mix knows the program.
    has_mix: bool,
}

/// What is due at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// Of the playhead.
    pub frame: f64,
    /// Another frame, when one is skimmed.
    pub shown: f64,
    pub rate: f64,
    pub is_waiting: bool,
    pub is_moving: bool,
    pub is_dragged: bool,
    pub jumps: u64,
    pub program: u64,
}

impl Moment {
    pub fn position(&self) -> Position {
        Position {
            frame: self.frame,
            rate: self.rate,
            waiting: self.is_waiting,
        }
    }
}

pub struct Transport {
    state: Mutex<State>,
    mix: LiveMix,
    clock: Arc<AudioClock>,
}

impl Transport {
    pub fn new(mix: LiveMix) -> Self {
        Self {
            state: Mutex::new(State {
                kind: Kind::Nothing,
                extent: Extent::NOTHING,
                motion: Motion::Still,
                frame: 0.0,
                skimmed: None,
                scrubbing: None,
                jumps: 0,
                changes: 0,
                program: 0,
                has_mix: false,
            }),
            clock: Arc::clone(mix.clock()),
            mix,
        }
    }

    /// Another program. A timeline after a timeline is a new revision of it and keeps the place.
    /// Returns the program's number.
    pub fn show(&self, kind: Kind, extent: Extent) -> u64 {
        self.change(|state| {
            state.program += 1;
            state.has_mix = false;
            if kind == Kind::Timeline && state.kind == kind {
                self.move_ends(state, extent);
                return state.program;
            }
            self.stand(state, 0.0);
            state.kind = kind;
            state.extent = extent;
            state.scrubbing = None;
            state.program
        })
    }

    /// The same program with the ends that are known now.
    pub fn revise(&self, extent: Extent) {
        self.change(|state| self.move_ends(state, extent));
    }

    fn move_ends(&self, state: &mut State, extent: Extent) {
        let frame = state.frame_at(&self.clock, HostTime::now());
        let is_same_time = state.extent.fps == extent.fps;
        state.extent = extent;
        let plays_past_the_end = state.is_moving() && frame >= extent.last;
        if plays_past_the_end {
            self.stand(state, extent.last);
        } else if !state.is_moving() {
            state.frame = frame.min(extent.farthest());
        } else if !is_same_time {
            let rate = state.rate();
            self.start(state, frame, rate);
        }
    }

    /// The mix of the program shown last.
    pub fn set_mix(&self, timeline: Arc<Timeline>, ducking: Arc<HashMap<Id, DuckCurve>>) {
        self.change(|state| {
            self.mix.show(timeline, ducking);
            state.has_mix = true;
            if let Motion::Cued {
                since, has_sound, ..
            } = &mut state.motion
            {
                *since = Instant::now();
                *has_sound = false;
                self.mix.cue(state.sample());
            }
        });
    }

    pub fn play(&self, rate: f64) {
        if rate == 0.0 {
            return self.pause();
        }
        self.change(|state| {
            if state.is_moving() && state.rate() == rate {
                return;
            }
            let frame = state.frame_at(&self.clock, HostTime::now());
            let from = match state.is_moving() {
                true => frame,
                false if rate > 0.0 && frame >= state.extent.last => 0.0,
                false if rate < 0.0 && frame <= 0.0 && state.extent.end.is_finite() => {
                    state.extent.farthest()
                }
                false => frame,
            };
            state.scrubbing = None;
            self.start(state, from, rate);
        });
    }

    pub fn pause(&self) {
        self.change(|state| {
            state.scrubbing = state.scrubbing.map(|_| 0.0);
            if state.is_moving() {
                let frame = state.frame_at(&self.clock, HostTime::now());
                self.stand(state, frame.floor());
            }
        });
    }

    /// While it plays, it goes on from there.
    pub fn seek(&self, frame: f64) {
        self.change(|state| {
            let frame = state.extent.whole(frame);
            let is_there = !state.is_moving() && state.skimmed.is_none() && state.frame == frame;
            if is_there {
                return;
            }
            let rate = state.rate();
            if state.is_moving() {
                self.start(state, frame, rate);
            } else {
                state.stand_at(frame);
            }
        });
    }

    /// Stands still until `end_scrub`.
    pub fn scrub(&self, frame: f64) {
        self.change(|state| {
            if state.scrubbing.is_none() {
                state.scrubbing = Some(state.rate());
            }
            let frame = state.extent.whole(frame);
            if state.is_moving() {
                self.stand(state, frame);
            } else if state.frame != frame || state.skimmed.is_some() {
                state.stand_at(frame);
            }
        });
    }

    pub fn end_scrub(&self) {
        self.change(|state| {
            let rate = state.scrubbing.take();
            if let Some(rate) = rate.filter(|rate| *rate != 0.0) {
                let frame = state.frame;
                self.start(state, frame, rate);
            }
        });
    }

    pub fn skim(&self, frame: Option<f64>) {
        self.change(|state| {
            let frame = frame.filter(|_| !state.is_moving() && state.scrubbing.is_none());
            let frame = frame.map(|frame| state.extent.whole(frame));
            if state.skimmed != frame {
                state.skimmed = frame;
                state.jumps += 1;
            }
        });
    }

    /// The beginning of the sound from a sample on is mixed.
    pub fn sound_is_ready(&self, sample: u64) {
        let mut state = self.lock();
        let is_asked = state.has_mix && state.sample() == sample;
        if let Motion::Cued { has_sound, .. } = &mut state.motion {
            *has_sound |= is_asked;
        }
    }

    pub fn pictures_are_ready(&self, jump: u64) {
        let mut state = self.lock();
        let is_asked = state.jumps == jump;
        if let Motion::Cued { has_pictures, .. } = &mut state.motion {
            *has_pictures |= is_asked;
        }
    }

    /// Lets what was cued play once it is ready or has waited long enough. Returns how long it may
    /// still wait.
    pub fn roll_when_ready(&self) -> Option<Duration> {
        let mut state = self.lock();
        let Motion::Cued {
            since,
            has_sound,
            has_pictures,
        } = state.motion
        else {
            return None;
        };
        if !state.has_mix {
            return None;
        }
        let left = LONGEST_WAIT.saturating_sub(since.elapsed());
        if !(has_sound && has_pictures || left.is_zero()) {
            return Some(left);
        }
        self.mix.roll();
        state.motion = Motion::Rolling;
        state.changes += 1;
        None
    }

    /// Stops at the end, or at the beginning on the way back. Returns how long until then.
    pub fn stop_at_the_end(&self) -> Option<Duration> {
        let mut state = self.lock();
        let rate = match state.motion {
            Motion::Rolling => 1.0,
            Motion::Shuttling { rate, .. } => rate,
            Motion::Still | Motion::Cued { .. } => return None,
        };
        let frame = state.frame_at(&self.clock, HostTime::now());
        let goal = if rate > 0.0 { state.extent.last } else { 0.0 };
        let left = (goal - frame) / (rate * state.extent.fps);
        if left > 0.0 {
            return Some(Duration::from_secs_f64(left.min(3600.0)));
        }
        self.stand(&mut state, goal);
        state.changes += 1;
        None
    }

    pub fn moment(&self, at: HostTime) -> Moment {
        self.lock().moment(&self.clock, at)
    }

    /// `None` when somebody else is changing it, which takes them a few microseconds.
    pub fn moment_without_waiting(&self, at: HostTime) -> Option<Moment> {
        const TRIES: usize = 2000;
        let state = (0..TRIES).find_map(|_| {
            std::hint::spin_loop();
            self.state.try_lock().ok()
        })?;
        Some(state.moment(&self.clock, at))
    }

    pub fn changes(&self) -> u64 {
        self.lock().changes
    }

    pub fn set_loudness_gain(&self, db: f64) {
        self.mix.set_loudness_gain(db);
    }

    pub fn set_volume(&self, volume: f32) {
        self.mix.set_volume(volume);
    }

    pub fn levels(&self) -> Option<Levels> {
        self.mix.levels()
    }

    fn start(&self, state: &mut State, frame: f64, rate: f64) {
        state.stand_at(frame);
        if rate != 1.0 {
            self.mix.pause();
            let since = HostTime::now();
            state.motion = Motion::Shuttling { since, rate };
            return;
        }
        state.motion = Motion::Cued {
            since: Instant::now(),
            has_sound: false,
            has_pictures: false,
        };
        if state.has_mix {
            self.mix.cue(state.sample());
        }
    }

    fn stand(&self, state: &mut State, frame: f64) {
        self.mix.pause();
        state.motion = Motion::Still;
        state.stand_at(frame);
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        state.changes += 1;
        change(&mut state)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn is_moving(&self) -> bool {
        self.motion != Motion::Still
    }

    fn rate(&self) -> f64 {
        match self.motion {
            Motion::Still => 0.0,
            Motion::Cued { .. } | Motion::Rolling => 1.0,
            Motion::Shuttling { rate, .. } => rate,
        }
    }

    fn stand_at(&mut self, frame: f64) {
        self.frame = frame;
        self.skimmed = None;
        self.jumps += 1;
    }

    fn sample(&self) -> u64 {
        (self.frame * self.extent.samples_per_frame()).round() as u64
    }

    fn frame_at(&self, clock: &AudioClock, at: HostTime) -> f64 {
        match self.motion {
            Motion::Still | Motion::Cued { .. } => self.frame,
            Motion::Rolling => {
                let heard = clock.heard(at);
                let frame = heard.map(|heard| heard.sample / self.extent.samples_per_frame());
                frame.map_or(self.frame, |frame| frame.clamp(0.0, self.extent.last))
            }
            Motion::Shuttling { since, rate } => {
                let run = at.0.saturating_sub(since.0) as f64 / 1e9 * self.extent.fps * rate;
                (self.frame + run).clamp(0.0, self.extent.farthest())
            }
        }
    }

    fn moment(&self, clock: &AudioClock, at: HostTime) -> Moment {
        let frame = self.frame_at(clock, at);
        let resumed = self.scrubbing.filter(|rate| *rate != 0.0);
        Moment {
            frame,
            shown: self.skimmed.unwrap_or(frame),
            rate: resumed.unwrap_or(self.rate()),
            is_waiting: resumed.is_some() || matches!(self.motion, Motion::Cued { .. }),
            is_moving: matches!(self.motion, Motion::Rolling | Motion::Shuttling { .. }),
            is_dragged: self.scrubbing.is_some() || self.skimmed.is_some(),
            jumps: self.jumps,
            program: self.program,
        }
    }
}
