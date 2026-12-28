//! A take: every device writes into a file of its own on a thread of its own, and all of them share
//! one clock. The files begin at the same moment and have the same length.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError};
use uncut_media::Rate;
use uncut_media::capture::{
    CaptureProblem, Part, PictureLine, Recorded, RecordedPart, SOUND_RATE, SoundLine, Take,
    TakePlan, Timing, Waits,
};
use uncut_media::trouble;

use super::devices::now;
use super::file::TakeFile;
use super::microphone::Loudest;
use super::samples::Picture;
use super::{Arrival, Open, Running};
use crate::KeepAwake;

/// Pictures and sounds that a file may be behind.
const ARRIVALS: usize = 256;
/// A camera that wakes up needs a few seconds.
const LONGEST_START: Duration = Duration::from_secs(12);
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// How late a picture may come, in seconds.
const LATE: f64 = 0.3;
/// How long the last sound of a take may be on its way, in seconds.
const LAST_WAIT: f64 = 0.6;
/// A camera or microphone that is silent for so long was unplugged.
const LONGEST_SILENCE: Duration = Duration::from_secs(4);
/// The recording stops while there's still room to complete its files.
const LEAST_ROOM: u64 = 400 * 1024 * 1024;

#[derive(Default)]
struct State {
    timing: Timing,
    /// The parts that wait for a first picture or sound.
    waiting: Vec<Part>,
    problem: Option<CaptureProblem>,
    /// In frames, once it is known.
    length: Option<u64>,
    is_cancelled: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    level: Loudest,
    waits: Waits,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fail(&self, problem: CaptureProblem) {
        self.state().problem.get_or_insert(problem);
        self.changed.notify_all();
    }

    fn has_first(&self, part: Part) {
        let mut state = self.state();
        state.waiting.retain(|it| *it != part);
        self.waits.set(state.waiting.first().copied());
        drop(state);
        self.changed.notify_all();
    }
}

type Written = Result<RecordedPart, CaptureProblem>;

pub struct MacTake {
    shared: Arc<Shared>,
    rate: Rate,
    files: Vec<(Part, JoinHandle<Option<Written>>)>,
    devices: Vec<Running>,
    _awake: KeepAwake,
}

impl MacTake {
    pub fn prepare(
        open: &dyn Open,
        plan: &TakePlan,
        waits: &Waits,
    ) -> Result<Self, CaptureProblem> {
        for (_, path) in &plan.inputs {
            if room_at(path).is_some_and(|room| room < LEAST_ROOM) {
                return Err(CaptureProblem::DiskFull);
            }
        }
        let shared = Arc::new(Shared {
            waits: waits.clone(),
            ..Shared::default()
        });
        // What this Mac plays may be nothing for a long time.
        let parts = plan.inputs.iter().map(|(input, _)| input.part());
        shared.state().waiting = parts.filter(|part| *part != Part::System).collect();
        let mut take = Self {
            shared: Arc::clone(&shared),
            rate: Rate::of(plan.fps),
            files: Vec::new(),
            devices: Vec::new(),
            _awake: KeepAwake::with_display("Uncut is recording"),
        };
        for (input, path) in &plan.inputs {
            let part = input.part();
            let (sent, arrivals) = crossbeam_channel::bounded(ARRIVALS);
            let file = Line {
                part,
                path: path.clone(),
                rate: take.rate,
                shared: Arc::clone(&shared),
                arrivals,
                file: None,
                has_first: part == Part::System,
                has_any: false,
                heard_at: Instant::now(),
            };
            let thread = thread::Builder::new().name(format!("uncut-take-{part:?}"));
            let failed = |error: std::io::Error| CaptureProblem::Failed(trouble::sentence(&error));
            let thread = thread.spawn(move || file.run()).map_err(failed)?;
            take.files.push((part, thread));
            let first = shared.state().waiting.first().copied();
            waits.set(first.or(Some(part)));
            take.devices.push(open.open(input, plan, sent)?);
        }
        take.wait_for_devices()?;
        Ok(take)
    }

    fn wait_for_devices(&self) -> Result<(), CaptureProblem> {
        let until = Instant::now() + LONGEST_START;
        let mut state = self.shared.state();
        while let Some(part) = state.waiting.first().copied()
            && state.problem.is_none()
        {
            if self.shared.waits.is_given_up() || Instant::now() > until {
                return Err(CaptureProblem::Silent(part));
            }
            let waited = self.shared.changed.wait_timeout(state, LOOK_EVERY);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        state.problem.clone().map_or(Ok(()), Err)
    }

    fn end(&mut self) -> Vec<(Part, Option<Written>)> {
        let files = self.files.drain(..);
        let files = files.map(|(part, thread)| (part, thread.join().ok().flatten()));
        let written = files.collect();
        self.devices.clear();
        written
    }
}

impl Take for MacTake {
    fn begin(&mut self) {
        self.shared.state().timing.run(now());
    }

    fn pause(&mut self) {
        self.shared.state().timing.hold(now());
    }

    fn resume(&mut self) {
        self.begin();
    }

    fn seconds(&self) -> f64 {
        self.shared.state().timing.until(now())
    }

    fn level(&self) -> f32 {
        self.shared.level.take()
    }

    fn problem(&self) -> Option<CaptureProblem> {
        self.shared.state().problem.clone()
    }

    fn finish(mut self: Box<Self>) -> Result<Recorded, CaptureProblem> {
        let frames = {
            let mut state = self.shared.state();
            state.timing.hold(now());
            let seconds = state.timing.until(now());
            let frames = (seconds * self.rate.per_second() + 1e-6).floor() as u64;
            state.length = Some(frames.max(1));
            frames.max(1)
        };
        let mut parts = Vec::new();
        let mut lost = Vec::new();
        for (_, written) in self.end() {
            match written {
                Some(Ok(part)) => parts.push(part),
                Some(Err(why)) => lost.push(why),
                None => {}
            }
        }
        if parts.is_empty() {
            let why = lost.pop().or_else(|| self.problem());
            return Err(why.unwrap_or(CaptureProblem::Failed("Nothing was recorded.".into())));
        }
        let told = self.problem();
        lost.retain(|why| Some(why) != told.as_ref());
        Ok(Recorded {
            seconds: frames as f64 / self.rate.per_second(),
            parts,
            lost,
        })
    }
}

impl Drop for MacTake {
    fn drop(&mut self) {
        self.shared.state().is_cancelled = true;
        self.end();
    }
}

/// One file of a take, on its thread.
struct Line {
    part: Part,
    path: PathBuf,
    rate: Rate,
    shared: Arc<Shared>,
    arrivals: Receiver<Arrival>,
    file: Option<TakeFile>,
    has_first: bool,
    /// Something came, before the take began or in it.
    has_any: bool,
    heard_at: Instant,
}

/// What makes a steady file of what arrives.
enum Order {
    Pictures(PictureLine<Picture>),
    Sound(SoundLine),
}

impl Line {
    /// None when the take was given up.
    fn run(mut self) -> Option<Written> {
        let mut order = match self.part.is_sound() {
            true => Order::Sound(SoundLine::default()),
            false => Order::Pictures(PictureLine::new(self.rate.per_second())),
        };
        let mut looked_for_room = Instant::now();
        let mut stopped_at = None;
        loop {
            let arrival = self.arrivals.recv_timeout(LOOK_EVERY);
            let (timing, length, is_cancelled) = {
                let state = self.shared.state();
                (state.timing.clone(), state.length, state.is_cancelled)
            };
            if is_cancelled {
                self.give_up();
                return None;
            }
            let is_over = match arrival {
                Ok(arrival) => self.take(arrival, &mut order, &timing),
                Err(RecvTimeoutError::Timeout) => Ok(false),
                Err(RecvTimeoutError::Disconnected) => {
                    thread::sleep(LOOK_EVERY);
                    Ok(true)
                }
            };
            let is_over = is_over.and_then(|over| {
                if timing.is_running() {
                    self.fill(&mut order, timing.until(now() - LATE))?;
                    self.watch_device();
                }
                Ok(over)
            });
            match is_over {
                Err(problem) => return Some(self.keep_what_there_is(problem)),
                Ok(is_over) => {
                    let Some(length) = length else {
                        self.watch_room(&mut looked_for_room);
                        continue;
                    };
                    let stopped = *stopped_at.get_or_insert_with(now);
                    if is_over || now() - stopped > LAST_WAIT {
                        return Some(self.complete(&mut order, length));
                    }
                }
            }
        }
    }

    /// True when nothing more is needed for a take that has ended.
    fn take(
        &mut self,
        arrival: Arrival,
        order: &mut Order,
        timing: &Timing,
    ) -> Result<bool, CaptureProblem> {
        self.heard_at = Instant::now();
        self.has_any = true;
        let is_after = |at: f64| timing.has_begun() && !timing.is_running() && self.is_ending(at);
        let is_over = match (arrival, order) {
            (Arrival::Picture(at, picture), Order::Pictures(line)) => {
                let is_over = is_after(at);
                if self.file.is_none() {
                    let file = TakeFile::of_pictures(&self.path, picture.size(), self.rate)?;
                    self.file = Some(file);
                }
                // The frame that is nearest to its moment is its first.
                let first = timing.until(at) - 0.5 / self.rate.per_second();
                show_until(self.file.as_ref(), line, first)?;
                line.show(picture);
                is_over
            }
            (Arrival::Sound(at, samples), Order::Sound(line)) => {
                let is_over = is_after(at + samples.len() as f64 / f64::from(SOUND_RATE));
                if self.part == Part::Microphone {
                    self.shared.level.hear(&samples);
                }
                let pieces = line.place(at, &samples, timing);
                self.hear(&pieces)?;
                is_over
            }
            (Arrival::Ended(problem), _) => {
                self.shared.fail(problem);
                true
            }
            _ => false,
        };
        if !self.has_first {
            self.has_first = true;
            self.shared.has_first(self.part);
        }
        Ok(is_over)
    }

    /// Whether the take had stopped by this moment.
    fn is_ending(&self, at: f64) -> bool {
        let state = self.shared.state();
        state.length.is_some() && state.timing.until(at) >= state.timing.until(f64::MAX)
    }

    fn hear(&mut self, pieces: &[uncut_media::capture::Piece]) -> Result<(), CaptureProblem> {
        if pieces.is_empty() {
            return Ok(());
        }
        if self.file.is_none() {
            self.file = Some(TakeFile::of_sound(&self.path, self.rate)?);
        }
        let file = self.file.as_mut().expect("it was just made");
        pieces.iter().try_for_each(|piece| file.hear(piece))
    }

    /// Nothing comes while nothing changes on the screen, but time goes on.
    fn fill(&self, order: &mut Order, seconds: f64) -> Result<(), CaptureProblem> {
        match order {
            Order::Pictures(line) => show_until(self.file.as_ref(), line, seconds),
            Order::Sound(_) => Ok(()),
        }
    }

    fn watch_device(&self) {
        let what = match self.part {
            Part::Camera => "The camera",
            Part::Microphone => "The microphone",
            Part::Screen | Part::System => return,
        };
        if self.heard_at.elapsed() > LONGEST_SILENCE {
            self.shared.fail(CaptureProblem::Gone(what.into()));
        }
    }

    fn watch_room(&self, looked: &mut Instant) {
        if looked.elapsed() < Duration::from_secs(1) {
            return;
        }
        *looked = Instant::now();
        if room_at(&self.path).is_some_and(|room| room < LEAST_ROOM) {
            self.shared.fail(CaptureProblem::DiskFull);
        }
    }

    fn complete(mut self, order: &mut Order, frames: u64) -> Written {
        if !self.has_any {
            return Err(CaptureProblem::Silent(self.part));
        }
        let seconds = frames as f64 / self.rate.per_second();
        match order {
            Order::Pictures(line) => show_until(self.file.as_ref(), line, seconds)?,
            Order::Sound(line) => {
                let rest = line.end(seconds);
                self.hear(rest.as_slice())?;
            }
        }
        let nothing = || CaptureProblem::Failed("Nothing was recorded.".into());
        let path = self.file.take().ok_or_else(nothing)?.finish(frames)?;
        Ok(RecordedPart {
            part: self.part,
            path,
        })
    }

    /// The file can't go on. All but its last seconds are good.
    fn keep_what_there_is(self, problem: CaptureProblem) -> Written {
        self.shared.fail(problem.clone());
        loop {
            let state = self.shared.state();
            let is_over = state.length.is_some() || state.is_cancelled;
            drop(state);
            if is_over {
                break;
            }
            while self.arrivals.try_recv().is_ok() {}
            thread::sleep(LOOK_EVERY);
        }
        let has_some = self.path.metadata().is_ok_and(|file| file.len() > 0);
        match has_some {
            true => Ok(RecordedPart {
                part: self.part,
                path: self.path,
            }),
            false => Err(problem),
        }
    }

    fn give_up(self) {
        match self.file {
            Some(file) => file.cancel(),
            None => {
                std::fs::remove_file(&self.path).ok();
            }
        }
    }
}

fn show_until(
    file: Option<&TakeFile>,
    line: &mut PictureLine<Picture>,
    seconds: f64,
) -> Result<(), CaptureProblem> {
    let Some(file) = file else { return Ok(()) };
    if let Some((picture, frames)) = line.frames_before(seconds) {
        for frame in frames {
            file.show(picture, frame)?;
        }
    }
    Ok(())
}

/// Bytes that are free on the disk of a file.
fn room_at(path: &Path) -> Option<u64> {
    let folder = path.parent()?;
    let folder = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: a `statfs` of zeros is valid, and the call fills it.
    let mut disk: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path ends with a zero, and the value to fill lives through the call.
    if unsafe { libc::statfs(folder.as_ptr(), &raw mut disk) } != 0 {
        return None;
    }
    Some(disk.f_bavail * u64::from(disk.f_bsize))
}
