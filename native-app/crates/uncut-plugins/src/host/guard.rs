//! Ends a program that works for Uncut when this program is killed before it can do so itself.

use std::io;
use std::process::Stdio;

use tokio::process::{Child, Command};

use crate::group::GroupId;

/// Waits for the end of its input, which comes when this program is gone in whatever way. The shell
/// of Debian takes no `kill -KILL --`.
const WATCH: &str = "while read -r line; do :; done; kill -s KILL -- \"-$1\" 2>/dev/null";

/// A shell that sleeps until then. Drop it before the program it is over.
#[derive(Debug)]
pub struct Guard(Child);

impl Guard {
    pub fn over(group: GroupId) -> io::Result<Self> {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", WATCH, "uncut-guard", &group.number().to_string()])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .kill_on_drop(true);
        Ok(Self(command.spawn()?))
    }
}

/// It must go before its input ends: the number of the group may belong to another program by then.
impl Drop for Guard {
    fn drop(&mut self) {
        if let Err(error) = self.0.start_kill() {
            tracing::debug!("a guard was gone already: {error}");
        }
    }
}
