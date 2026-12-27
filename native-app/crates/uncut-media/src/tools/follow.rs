use std::io;
use std::process::{ChildStderr, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group, setpriority_pgrp};

use super::run::Group;
use super::stream::{Ready, read_some, wait_readable};
use crate::Cancel;
use uncut_compat::trouble;

const STOP_CHECK: Duration = Duration::from_millis(50);
/// How long output may still arrive after the tool has ended.
const DRAIN: Duration = Duration::from_secs(2);
const MOST_MESSAGES: usize = 16 * 1024;
/// Lets everything else on the computer go first.
const LOW_PRIORITY: i32 = 10;

/// Lets a tool that is followed wait, whatever it's doing. Clones hold the same ones.
#[derive(Clone, Debug, Default)]
pub struct Hold {
    asked: Arc<AtomicBool>,
}

impl Hold {
    pub fn set(&self, is_held: bool) {
        self.asked.store(is_held, Ordering::Relaxed);
    }

    pub fn is_held(&self) -> bool {
        self.asked.load(Ordering::Relaxed)
    }
}

/// Who may stop a tool that is followed, and when.
#[derive(Clone, Debug)]
pub struct Reins {
    pub cancel: Cancel,
    pub hold: Hold,
    /// Time held doesn't count.
    pub limit: Duration,
}

/// How a tool ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// A tool stopped by a signal has the code 128.
    pub code: i32,
    /// The last of what it said.
    pub messages: String,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FollowError {
    #[error("it was cancelled")]
    Cancelled,
    #[error("it took too long")]
    TooLong,
    #[error("{0}")]
    Broken(String),
}

impl From<io::Error> for FollowError {
    fn from(error: io::Error) -> Self {
        Self::Broken(trouble::reason(&error))
    }
}

/// Runs a long job of a tool at a low priority. Its output goes to `on_output` as it comes, and what
/// it says to `on_line`, a line at a time.
pub fn follow(
    mut command: Command,
    reins: &Reins,
    on_output: &mut dyn FnMut(&[u8]),
    on_line: &mut dyn FnMut(&str),
) -> Result<Ended, FollowError> {
    if reins.cancel.is_cancelled() {
        return Err(FollowError::Cancelled);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut group = Group::spawn(&mut command)?;
    let leader = Pid::from_child(&group.child);
    let _ = setpriority_pgrp(Some(leader), LOW_PRIORITY);
    let mut followed = Followed {
        output: group.child.stdout.take(),
        messages: group.child.stderr.take(),
        chunk: Vec::new(),
        lines: Lines::default(),
    };
    let mut clock = Clock::new(reins, leader);
    let mut ended: Option<(i32, Instant)> = None;
    loop {
        clock.check()?;
        let is_open = followed.read(on_output, on_line)?;
        if ended.is_none() {
            ended = group.exit_code()?.map(|code| (code, Instant::now()));
        }
        if let Some((code, since)) = ended
            && (!is_open || since.elapsed() > DRAIN)
        {
            let messages = followed.lines.finish(on_line);
            return Ok(Ended { code, messages });
        }
    }
}

struct Clock<'a> {
    reins: &'a Reins,
    leader: Pid,
    worked: Duration,
    since: Instant,
    is_held: bool,
}

impl<'a> Clock<'a> {
    fn new(reins: &'a Reins, leader: Pid) -> Self {
        Self {
            reins,
            leader,
            worked: Duration::ZERO,
            since: Instant::now(),
            is_held: false,
        }
    }

    fn check(&mut self) -> Result<(), FollowError> {
        if self.reins.cancel.is_cancelled() {
            return Err(FollowError::Cancelled);
        }
        let now = Instant::now();
        if !self.is_held {
            self.worked += now - self.since;
        }
        self.since = now;
        if self.worked > self.reins.limit {
            return Err(FollowError::TooLong);
        }
        let is_held = self.reins.hold.is_held();
        if is_held != self.is_held {
            self.is_held = is_held;
            let signal = if is_held { Signal::STOP } else { Signal::CONT };
            let _ = kill_process_group(self.leader, signal);
        }
        Ok(())
    }
}

struct Followed {
    output: Option<ChildStdout>,
    messages: Option<ChildStderr>,
    chunk: Vec<u8>,
    lines: Lines,
}

impl Followed {
    /// Waits a moment for bytes and hands them on. False once both pipes have ended.
    fn read(
        &mut self,
        on_output: &mut dyn FnMut(&[u8]),
        on_line: &mut dyn FnMut(&str),
    ) -> io::Result<bool> {
        self.chunk.clear();
        let ready = match (&self.output, &self.messages) {
            (Some(output), Some(messages)) => wait_readable(&[output, messages], STOP_CHECK)?,
            (Some(output), None) => wait_readable(&[output], STOP_CHECK)?,
            (None, Some(messages)) => match wait_readable(&[messages], STOP_CHECK)? {
                Ready::Nothing => Ready::Nothing,
                _ => Ready::Second,
            },
            (None, None) => {
                std::thread::sleep(STOP_CHECK / 10);
                return Ok(false);
            }
        };
        if ready == Ready::First
            && let Some(output) = &mut self.output
        {
            if read_some(output, &mut self.chunk)? == 0 {
                self.output = None;
            } else {
                on_output(&self.chunk);
            }
        }
        // Messages wait behind output, so they are looked at after every piece of it.
        while let Some(messages) = &mut self.messages
            && wait_readable(&[&*messages], Duration::ZERO)? != Ready::Nothing
        {
            self.chunk.clear();
            if read_some(messages, &mut self.chunk)? == 0 {
                self.messages = None;
            }
            self.lines.add(&self.chunk, on_line);
        }
        Ok(true)
    }
}

/// Text cut into lines, whether they end as on Unix, on Windows or with a return.
#[derive(Default)]
struct Lines {
    partial: Vec<u8>,
    last: Vec<u8>,
}

impl Lines {
    fn add(&mut self, bytes: &[u8], on_line: &mut dyn FnMut(&str)) {
        self.last.extend_from_slice(bytes);
        let excess = self.last.len().saturating_sub(MOST_MESSAGES);
        self.last.drain(..excess);
        for byte in bytes {
            if matches!(byte, b'\n' | b'\r') {
                self.tell(on_line);
            } else {
                self.partial.push(*byte);
            }
        }
    }

    fn tell(&mut self, on_line: &mut dyn FnMut(&str)) {
        if !self.partial.is_empty() {
            on_line(&String::from_utf8_lossy(&self.partial));
            self.partial.clear();
        }
    }

    fn finish(&mut self, on_line: &mut dyn FnMut(&str)) -> String {
        self.tell(on_line);
        String::from_utf8_lossy(&self.last).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reins(limit: Duration) -> Reins {
        Reins {
            cancel: Cancel::default(),
            hold: Hold::default(),
            limit,
        }
    }

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn output_lines_and_the_code_arrive() {
        let (mut output, mut lines) = (Vec::new(), Vec::new());
        let script = "printf abc; printf 'one\\r\\ntwo\\rthree' >&2; exit 3";
        let ended = follow(
            shell(script),
            &reins(Duration::from_secs(5)),
            &mut |bytes| output.extend_from_slice(bytes),
            &mut |line| lines.push(line.to_owned()),
        );
        let ended = ended.unwrap();
        assert_eq!((ended.code, output.as_slice()), (3, &b"abc"[..]));
        assert_eq!(lines, ["one", "two", "three"]);
        assert_eq!(ended.messages, "one\r\ntwo\rthree");
    }

    #[test]
    fn a_cancelled_or_endless_tool_is_gone_with_its_children() {
        let quiet = |reins: &Reins| {
            follow(
                shell("sleep 30 & sleep 30"),
                reins,
                &mut |_| {},
                &mut |_| {},
            )
        };
        let started = Instant::now();
        let short = reins(Duration::from_millis(200));
        assert_eq!(quiet(&short), Err(FollowError::TooLong));
        let asked = reins(Duration::from_secs(60));
        let cancel = asked.cancel.clone();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            cancel.cancel();
        });
        assert_eq!(quiet(&asked), Err(FollowError::Cancelled));
        later.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_held_tool_waits_and_goes_on() {
        let asked = reins(Duration::from_millis(400));
        asked.hold.set(true);
        let hold = asked.hold.clone();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            hold.set(false);
        });
        let started = Instant::now();
        let ended = follow(
            shell("sleep 0.1; echo done"),
            &asked,
            &mut |_| {},
            &mut |_| {},
        );
        assert_eq!(ended.unwrap().code, 0);
        assert!(started.elapsed() > Duration::from_millis(600));
        later.join().unwrap();
    }
}
