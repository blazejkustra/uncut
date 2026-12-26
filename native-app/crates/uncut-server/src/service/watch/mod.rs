//! Notices that something outside Uncut has changed a project's file.

#[cfg(any(target_os = "linux", target_os = "android"))]
mod inotify;
#[cfg(target_vendor = "apple")]
mod kqueue;

use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use rustix::fd::OwnedFd;
use rustix::pipe::pipe;

#[cfg(any(target_os = "linux", target_os = "android"))]
use inotify::FileEvents;
#[cfg(target_vendor = "apple")]
use kqueue::FileEvents;

/// Programs save in several steps. The file is looked at when it was quiet for this long.
const QUIET: Duration = Duration::from_millis(200);
/// A file that never rests is looked at after this long all the same.
const LONGEST_WAIT: Duration = Duration::from_millis(600);
/// A file that can't be loaded may be half written. This long without a change, and it is not.
const UNFINISHED: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileState {
    /// What the file says is known, or why it can't be loaded was told.
    Settled,
    /// It can't be loaded as it is now.
    Unusable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Changed,
    TimedOut,
    Stopped,
}

/// Watches one project until it is dropped.
#[derive(Debug)]
pub(crate) struct Watcher {
    /// Closing it ends the thread.
    _alive: OwnedFd,
}

impl Watcher {
    /// `check` looks at the file and is told whether this is its last word on it. It returns
    /// nothing when there is no one left to tell.
    pub fn start(
        folder: &Path,
        check: impl Fn(bool) -> Option<FileState> + Send + 'static,
    ) -> io::Result<Self> {
        let (stopped, alive) = pipe()?;
        let events = FileEvents::of(folder, stopped)?;
        thread::Builder::new()
            .name("uncut-watch".to_string())
            .spawn(move || {
                if let Err(error) = watch(events, check) {
                    tracing::warn!("stopped watching project.json: {error}");
                }
            })?;
        Ok(Self { _alive: alive })
    }
}

fn watch(mut events: FileEvents, check: impl Fn(bool) -> Option<FileState>) -> io::Result<()> {
    let mut event = events.next(None)?;
    while event == Event::Changed {
        if gather(&mut events)? == Event::Stopped {
            return Ok(());
        }
        let Some(state) = check(false) else {
            return Ok(());
        };
        event = match state {
            FileState::Settled => events.next(None)?,
            FileState::Unusable => events.next(Some(UNFINISHED))?,
        };
        if event == Event::TimedOut {
            check(true);
            event = events.next(None)?;
        }
    }
    Ok(())
}

/// Waits until the file rests.
fn gather(events: &mut FileEvents) -> io::Result<Event> {
    let start = Instant::now();
    loop {
        let left = LONGEST_WAIT.saturating_sub(start.elapsed());
        let event = events.next(Some(QUIET.min(left)))?;
        if event != Event::Changed || left.is_zero() {
            return Ok(event);
        }
    }
}
