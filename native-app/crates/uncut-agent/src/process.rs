//! Programs in a process group of their own, so that stopping one also stops what it started.

use std::io;

use rustix::process::{Pid, Signal, kill_process_group};
use tokio::process::{Child, Command};

/// Dropping it kills the group.
#[derive(Debug)]
pub struct Group {
    child: Child,
    id: GroupId,
}

#[derive(Clone, Copy, Debug)]
pub struct GroupId(Pid);

impl Group {
    pub fn start(command: &mut Command) -> io::Result<Self> {
        let child = command.process_group(0).kill_on_drop(true).spawn()?;
        let id = child.id().and_then(|id| Pid::from_raw(id.cast_signed()));
        let id = id.ok_or_else(|| io::Error::other("the program ended at once"))?;
        Ok(Self {
            child,
            id: GroupId(id),
        })
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    pub fn id(&self) -> GroupId {
        self.id
    }

    pub fn kill(&self) {
        self.id.kill();
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

impl GroupId {
    pub fn of(number: i32) -> Option<Self> {
        Pid::from_raw(number).map(Self)
    }

    pub fn number(self) -> i32 {
        self.0.as_raw_nonzero().get()
    }

    pub fn interrupt(self) {
        self.signal(Signal::INT);
    }

    pub fn kill(self) {
        self.signal(Signal::KILL);
    }

    /// A group that has ended is no error.
    fn signal(self, signal: Signal) {
        if let Err(error) = kill_process_group(self.0, signal)
            && error != rustix::io::Errno::SRCH
        {
            tracing::debug!("couldn't signal a process group: {error}");
        }
    }
}
