use std::io;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::Duration;

use rustix::event::kqueue::{
    Event as Kevent, EventFilter, EventFlags, VnodeEvents, kevent, kqueue,
};
use rustix::fd::{AsRawFd, OwnedFd};
use rustix::fs::{Mode, OFlags, open};

use super::Event;

/// Changes of `project.json` and of the folder it is in. Most programs replace the file whole,
/// which only the folder shows, and some write into it, which only the file shows.
#[derive(Debug)]
pub(super) struct FileEvents {
    queue: OwnedFd,
    path: PathBuf,
    _folder: OwnedFd,
    file: Option<OwnedFd>,
    stopped: OwnedFd,
}

impl FileEvents {
    /// `stopped` ends the watch when its other end is closed.
    pub fn of(folder: &Path, stopped: OwnedFd) -> io::Result<Self> {
        let mut events = Self {
            queue: kqueue()?,
            path: folder.join("project.json"),
            _folder: open_to_watch(folder)?,
            file: None,
            stopped,
        };
        events.add(vnode(&events._folder), EventFlags::ADD | EventFlags::CLEAR)?;
        events.add(
            EventFilter::Read(events.stopped.as_raw_fd()),
            EventFlags::ADD,
        )?;
        events.follow_file()?;
        Ok(events)
    }

    /// Waits without limit when none is given.
    pub fn next(&mut self, limit: Option<Duration>) -> io::Result<Event> {
        let mut storage = [MaybeUninit::<Kevent>::uninit(); 8];
        let seen = loop {
            // SAFETY: every descriptor in the queue belongs to `self`, and closing one takes its
            // events out of the queue.
            match unsafe { kevent(&self.queue, &[], &mut storage, limit) } {
                Err(rustix::io::Errno::INTR) => {}
                seen => break seen?.0,
            }
        };
        if seen.is_empty() {
            return Ok(Event::TimedOut);
        }
        let is_read = |event: &Kevent| matches!(event.filter(), EventFilter::Read(_));
        if seen.iter().any(is_read) {
            return Ok(Event::Stopped);
        }
        self.follow_file()?;
        Ok(Event::Changed)
    }

    /// The name may lead to another file now.
    fn follow_file(&mut self) -> io::Result<()> {
        let file = open_to_watch(&self.path).ok();
        if let Some(file) = &file {
            self.add(vnode(file), EventFlags::ADD | EventFlags::CLEAR)?;
        }
        self.file = file;
        Ok(())
    }

    fn add(&self, filter: EventFilter, flags: EventFlags) -> io::Result<()> {
        let mut nothing: [MaybeUninit<Kevent>; 0] = [];
        let change = Kevent::new(filter, flags, null_mut());
        // SAFETY: the caller's descriptor belongs to `self` or is about to, for as long as it is
        // in the queue.
        unsafe { kevent(&self.queue, &[change], &mut nothing, None) }?;
        Ok(())
    }
}

fn vnode(file: &OwnedFd) -> EventFilter {
    EventFilter::Vnode {
        vnode: file.as_raw_fd(),
        flags: VnodeEvents::WRITE | VnodeEvents::EXTEND | VnodeEvents::DELETE | VnodeEvents::RENAME,
    }
}

/// Doesn't keep a volume from being unmounted.
fn open_to_watch(path: &Path) -> io::Result<OwnedFd> {
    let flags = OFlags::from_bits_retain(libc::O_EVTONLY as _) | OFlags::CLOEXEC;
    Ok(open(path, flags, Mode::empty())?)
}
