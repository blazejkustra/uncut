//! A project changes hands. A program that works for an agent alone (`uncut mcp`) gives it to
//! whoever asks, as soon as its call is over: the one that wants it leaves a note beside the lock.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use uncut_compat::trouble;

use crate::error::{ProjectError, Reason};
use crate::file_lock::{FileLock, Held, owner_text, remove_if_same};
use crate::in_project::write_in_project;
use crate::projects::CACHE;

const LOCK: &str = "open";
const WANTED: &str = ".cache/open.wanted";
const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(20);
/// How long a program waits for a project that an agent works on.
const PATIENCE: Duration = Duration::from_secs(5);
/// Past this age nobody waits with the note any more.
const LONGEST_WAIT: Duration = Duration::from_secs(6);

/// Whether another program waits for the project.
pub fn is_wanted(folder: &Path) -> bool {
    let note = Held::read(&folder.join(WANTED));
    note.is_some_and(|note| {
        note.pid != Some(std::process::id()) && !note.is_stale() && note.age() < LONGEST_WAIT
    })
}

/// The project's lock. `gives_way`: this program works for an agent and lets go of it for others.
/// Where no lock can be made, in a read-only folder for example, the user's project opens without a
/// guard (None), and one for an agent doesn't.
pub(crate) fn take_lock(folder: &Path, gives_way: bool) -> Result<Option<FileLock>, ProjectError> {
    let file = folder.join(CACHE).join(LOCK);
    let take = || FileLock::try_take_to_lend(&file, gives_way);
    let is_free = || !gives_way || !is_wanted(folder);
    if is_free() {
        match take() {
            Ok(Some(lock)) => return Ok(Some(lock)),
            Err(error) if gives_way => return Err(no_guard(folder, &error)),
            Err(_) => return Ok(None),
            Ok(None) => {}
        }
    }
    let mut note = Note::of(folder);
    let until = Instant::now() + PATIENCE;
    loop {
        let holder = FileLock::held(&file);
        let is_lent = holder.as_ref().is_none_or(Held::is_lent);
        if !is_lent || Instant::now() >= until {
            return Err(refusal(folder, holder.as_ref()));
        }
        if is_free() {
            if let Ok(Some(lock)) = take() {
                return Ok(Some(lock));
            }
            note.leave();
        }
        thread::sleep(LOOKS_AGAIN_AFTER);
    }
}

fn no_guard(folder: &Path, error: &io::Error) -> ProjectError {
    let message = format!(
        "{CACHE}/{LOCK}.lock can't be written, which keeps other programs from changing the project while an agent works on it. {}",
        trouble::sentence(error)
    );
    ProjectError::new(Reason::Io, message).at(folder)
}

fn refusal(folder: &Path, holder: Option<&Held>) -> ProjectError {
    let (reason, message) = match holder {
        Some(holder) if !holder.is_lent() => (
            Reason::OpenElsewhere,
            "This project is open in another Uncut window.",
        ),
        _ => (
            Reason::AgentAtWork,
            "An agent is working on this project. Try again when it has finished.",
        ),
    };
    let mut error = ProjectError::new(reason, message).at(folder);
    error.holder = holder.and_then(|holder| holder.pid);
    error
}

/// Says that this program waits, until it is dropped.
struct Note {
    folder: PathBuf,
    path: PathBuf,
    text: String,
}

impl Note {
    fn of(folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            path: folder.join(WANTED),
            text: owner_text(None, false),
        }
    }

    /// Also when somebody else's note was there and is gone.
    fn leave(&mut self) {
        let is_there = |text: io::Result<String>| text.is_ok_and(|text| text == self.text);
        if !is_there(fs::read_to_string(&self.path)) {
            let _ = write_in_project(&self.folder, WANTED, &self.text);
        }
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        if fs::read_to_string(&self.path).is_ok_and(|text| text == self.text) {
            remove_if_same(&self.path, Some(&self.text));
        }
    }
}
