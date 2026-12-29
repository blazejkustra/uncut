use std::io;
use std::mem::MaybeUninit;
use std::path::Path;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fd::OwnedFd;
use rustix::fs::inotify::{CreateFlags, Reader, WatchFlags, add_watch, init};

use super::Event;

const FILE: &[u8] = b"project.json";

/// Changes of the names in a project's folder and of what is written to its files.
#[derive(Debug)]
pub(super) struct FileEvents {
    notes: OwnedFd,
    stopped: OwnedFd,
}

impl FileEvents {
    /// `stopped` ends the watch when its other end is closed.
    pub fn of(folder: &Path, stopped: OwnedFd) -> io::Result<Self> {
        let notes = init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        let changes = WatchFlags::MODIFY
            | WatchFlags::CLOSE_WRITE
            | WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVED_TO;
        add_watch(&notes, folder, changes | WatchFlags::ONLYDIR)?;
        Ok(Self { notes, stopped })
    }

    /// Waits without limit when none is given. Other files of the folder pass unnoticed.
    pub fn next(&mut self, limit: Option<Duration>) -> io::Result<Event> {
        let start = std::time::Instant::now();
        loop {
            let left = limit.map(|limit| limit.saturating_sub(start.elapsed()));
            let event = self.wait(left)?;
            if event != Event::Changed || self.is_about_the_project()? {
                return Ok(event);
            }
        }
    }

    fn wait(&self, limit: Option<Duration>) -> io::Result<Event> {
        let limit = limit.and_then(|limit| Timespec::try_from(limit).ok());
        let mut waited = [
            PollFd::new(&self.stopped, PollFlags::IN),
            PollFd::new(&self.notes, PollFlags::IN),
        ];
        loop {
            match poll(&mut waited, limit.as_ref()) {
                Err(rustix::io::Errno::INTR) => {}
                count => {
                    count?;
                    break;
                }
            }
        }
        Ok(if !waited[0].revents().is_empty() {
            Event::Stopped
        } else if !waited[1].revents().is_empty() {
            Event::Changed
        } else {
            Event::TimedOut
        })
    }

    fn is_about_the_project(&self) -> io::Result<bool> {
        let mut storage = [MaybeUninit::uninit(); 4096];
        let mut notes = Reader::new(&self.notes, &mut storage);
        let mut is_about = false;
        loop {
            match notes.next() {
                Ok(note) => {
                    let name = note.file_name().map(|name| name.to_bytes());
                    let is_overflow = note
                        .events()
                        .contains(rustix::fs::inotify::ReadFlags::QUEUE_OVERFLOW);
                    is_about |= is_overflow || name == Some(FILE);
                }
                Err(rustix::io::Errno::WOULDBLOCK) => return Ok(is_about),
                Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}
