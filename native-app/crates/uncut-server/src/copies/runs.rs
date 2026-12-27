//! Backwards copies that are being made. Everybody who asks for the same one waits for one run, and
//! it stops when nobody waits any more.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use uncut_media::tools::{Hold, Reins, Tools};
use uncut_media::{
    BackwardsCopy, Cancel, CopyFile, MediaError, copy_time_limit, make_backwards_copy,
};

const CANCEL_CHECK: Duration = Duration::from_millis(50);
const TIME_TO_STOP: Duration = Duration::from_secs(5);

/// Why there is no copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NoCopy {
    Cancelled,
    /// A sentence for the user.
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Asker {
    /// Waits while the computer is needed for something else.
    Preview,
    /// Can't go on without the copy.
    Export,
}

pub(super) struct Runs {
    tools: Tools,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    runs: HashMap<PathBuf, Entry>,
    /// Finished copies that somebody reads, and how many do.
    pins: HashMap<PathBuf, usize>,
    is_held: bool,
    is_closed: bool,
}

struct Entry {
    run: Arc<Run>,
    askers: usize,
    urgent_askers: usize,
}

#[derive(Default)]
struct Run {
    cancel: Cancel,
    hold: Hold,
    steps: Mutex<(usize, usize)>,
    outcome: OnceLock<Result<PathBuf, NoCopy>>,
}

impl Runs {
    pub fn new(tools: Tools) -> Arc<Self> {
        Arc::new(Self {
            tools,
            state: Mutex::default(),
            changed: Condvar::new(),
        })
    }

    /// Makes a copy unless it is there, and tells how many steps of all are done. Blocks.
    pub fn make(
        self: &Arc<Self>,
        copy: &BackwardsCopy,
        asker: Asker,
        cancel: &Cancel,
        on_step: &mut dyn FnMut(usize, usize),
    ) -> Result<PathBuf, NoCopy> {
        let place = place_of(copy);
        let mut state = self.state();
        let run = loop {
            if let Some(path) = copy.find() {
                return Ok(path);
            }
            if cancel.is_cancelled() || state.is_closed {
                return Err(NoCopy::Cancelled);
            }
            match state.runs.get(&place) {
                Some(stopping) if stopping.run.cancel.is_cancelled() => {
                    state = self.wait(state);
                }
                Some(entry) => break Arc::clone(&entry.run),
                None => break self.begin(&mut state, copy),
            }
        };
        state.count(&place, &run, asker, |askers| askers + 1);
        drop(state);
        let outcome = self.wait_for(&run, cancel, on_step);
        self.state().count(&place, &run, asker, |askers| askers - 1);
        outcome
    }

    fn begin(self: &Arc<Self>, state: &mut State, copy: &BackwardsCopy) -> Arc<Run> {
        let run = Arc::<Run>::default();
        let entry = Entry {
            run: Arc::clone(&run),
            askers: 0,
            urgent_askers: 0,
        };
        state.runs.insert(place_of(copy), entry);
        let (runs, copy, own) = (Arc::clone(self), copy.clone(), Arc::clone(&run));
        thread::spawn(move || {
            let made = own.work(&runs.tools, &copy);
            let _ = own.outcome.set(made);
            runs.state().runs.remove(&place_of(&copy));
            runs.changed.notify_all();
        });
        run
    }

    fn wait_for(
        &self,
        run: &Run,
        cancel: &Cancel,
        on_step: &mut dyn FnMut(usize, usize),
    ) -> Result<PathBuf, NoCopy> {
        let mut told = (0, 0);
        loop {
            let steps = *lock(&run.steps);
            if steps != told {
                told = steps;
                on_step(steps.0, steps.1);
            }
            if let Some(outcome) = run.outcome.get() {
                return outcome.clone();
            }
            if cancel.is_cancelled() {
                return Err(NoCopy::Cancelled);
            }
            drop(self.wait(self.state()));
        }
    }

    /// Lets the runs wait that only the preview needs.
    pub fn hold(&self, is_held: bool) {
        let mut state = self.state();
        state.is_held = is_held;
        state.runs.values().for_each(|entry| entry.hold(is_held));
    }

    /// Keeps copies where they are until the answer is dropped.
    pub fn pin(self: &Arc<Self>, copies: &[BackwardsCopy]) -> Pins {
        let places: Vec<_> = copies.iter().map(place_of).collect();
        let mut state = self.state();
        for place in &places {
            *state.pins.entry(place.clone()).or_default() += 1;
        }
        Pins {
            runs: Arc::clone(self),
            places,
        }
    }

    /// Removes a file of the folder of copies, unless its copy is made or read.
    pub fn remove_unused(&self, folder: &Path, file: &CopyFile) {
        let place = folder.join(&file.name);
        let state = self.state();
        if state.runs.contains_key(&place) || state.pins.contains_key(&place) {
            return;
        }
        super::remove(file);
    }

    /// Stops all of them, and waits until they have cleaned up.
    pub fn close(&self) {
        let mut state = self.state();
        state.is_closed = true;
        for entry in state.runs.values() {
            entry.run.cancel.cancel();
        }
        let since = Instant::now();
        while !state.runs.is_empty() && since.elapsed() < TIME_TO_STOP {
            state = self.wait(state);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        let waited = self.changed.wait_timeout(state, CANCEL_CHECK);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }
}

impl State {
    fn count(&mut self, place: &Path, run: &Arc<Run>, asker: Asker, change: fn(usize) -> usize) {
        let entry = self.runs.get_mut(place);
        let Some(entry) = entry.filter(|entry| Arc::ptr_eq(&entry.run, run)) else {
            return;
        };
        entry.askers = change(entry.askers);
        if asker == Asker::Export {
            entry.urgent_askers = change(entry.urgent_askers);
        }
        if entry.askers == 0 {
            entry.run.cancel.cancel();
        }
        entry.hold(self.is_held);
    }
}

impl Entry {
    fn hold(&self, is_held: bool) {
        self.run.hold.set(is_held && self.urgent_askers == 0);
    }
}

impl Run {
    fn work(&self, tools: &Tools, copy: &BackwardsCopy) -> Result<PathBuf, NoCopy> {
        let seconds = (copy.to - copy.from) as f64 / copy.fps;
        let reins = Reins {
            cancel: self.cancel.clone(),
            hold: self.hold.clone(),
            limit: copy_time_limit(seconds),
        };
        let mut on_step = |done, all| *lock(&self.steps) = (done, all);
        let made = make_backwards_copy(tools, copy, &reins, &mut on_step);
        made.map_err(|error| match error {
            MediaError::Cancelled => NoCopy::Cancelled,
            MediaError::MissingTool(_) => NoCopy::Failed("ffmpeg isn't installed.".into()),
            MediaError::Unreadable(why) => NoCopy::Failed(why),
            error => NoCopy::Failed(format!("ffmpeg couldn't reverse the clip: {error}")),
        })
    }
}

/// Copies that nobody may remove yet.
pub(crate) struct Pins {
    runs: Arc<Runs>,
    places: Vec<PathBuf>,
}

impl Drop for Pins {
    fn drop(&mut self) {
        let mut state = self.runs.state();
        for place in &self.places {
            if let Some(count) = state.pins.get_mut(place) {
                *count -= 1;
            }
        }
        state.pins.retain(|_, count| *count > 0);
    }
}

fn place_of(copy: &BackwardsCopy) -> PathBuf {
    BackwardsCopy::folder(&copy.project).join(copy.name())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
