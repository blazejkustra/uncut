use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

use super::stream::{Ready, read_some, wait_readable};
use uncut_compat::trouble;

const EXIT_CHECK: Duration = Duration::from_millis(10);

pub struct Limits {
    pub time: Duration,
    /// The tool is stopped once it has printed more than this.
    pub bytes: usize,
    /// How long output may still arrive after the tool has ended.
    pub drain: Duration,
}

impl Limits {
    pub fn new(time: Duration, bytes: usize) -> Self {
        Self {
            time,
            bytes,
            drain: Duration::from_millis(200),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It ran to its end. A tool stopped by a signal has the code 128.
    Done {
        code: i32,
        output: Vec<u8>,
    },
    TimedOut,
    TooMuchOutput,
    /// It couldn't start.
    Failed(String),
}

impl Outcome {
    /// What the tool printed, when it ended well.
    pub fn success(self) -> Option<Vec<u8>> {
        match self {
            Self::Done { code: 0, output } => Some(output),
            _ => None,
        }
    }
}

/// Runs a tool and collects what it prints, whatever the tool does: one that can't start, floods,
/// hangs, or leaves a child holding the pipe all end up as an outcome.
pub fn run(mut command: Command, limits: &Limits) -> Outcome {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match Group::spawn(&mut command) {
        Ok(group) => {
            collect(group, limits).unwrap_or_else(|error| Outcome::Failed(trouble::reason(&error)))
        }
        Err(error) => Outcome::Failed(start_problem(&error)),
    }
}

fn collect(mut group: Group, limits: &Limits) -> io::Result<Outcome> {
    let mut pipe = group.child.stdout.take();
    let deadline = Instant::now() + limits.time;
    let mut output = Vec::new();
    let mut drained_by = None;
    loop {
        if let Some(open) = &mut pipe {
            if wait_readable(&[&*open], EXIT_CHECK)? != Ready::Nothing
                && read_some(open, &mut output)? == 0
            {
                pipe = None;
            }
        } else {
            std::thread::sleep(EXIT_CHECK);
        }
        if output.len() > limits.bytes {
            return Ok(Outcome::TooMuchOutput);
        }
        let now = Instant::now();
        if let Some(code) = group.exit_code()? {
            let drained_by = *drained_by.get_or_insert(now + limits.drain);
            if pipe.is_none() || now >= drained_by {
                return Ok(Outcome::Done { code, output });
            }
        } else if now >= deadline {
            return Ok(Outcome::TimedOut);
        }
    }
}

fn start_problem(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "it doesn't exist".into(),
        io::ErrorKind::PermissionDenied => "it isn't allowed to run".into(),
        _ if error.raw_os_error() == Some(rustix::io::Errno::NOEXEC.raw_os_error()) => {
            "it isn't a valid program".into()
        }
        _ => trouble::reason(error),
    }
}

/// The groups that run, by their leaders, none of them reaped yet: their numbers are still theirs.
struct Running {
    leaders: Vec<Pid>,
    takes_more: bool,
}

static RUNNING: Mutex<Running> = Mutex::new(Running {
    leaders: Vec::new(),
    takes_more: true,
});

fn running() -> MutexGuard<'static, Running> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Kills every tool of this process. Whoever waits for one gets an error. For a process that has to
/// end now.
pub fn stop_all_tools() {
    running().stop_all();
}

/// Kills every tool of this process and lets no other one start: a lane whose decoder ends would
/// begin again with another one.
pub fn end_all_tools() {
    let mut running = running();
    running.takes_more = false;
    running.stop_all();
}

impl Running {
    fn stop_all(&self) {
        for leader in &self.leaders {
            let _ = kill_process_group(*leader, Signal::KILL);
        }
    }
}

/// Kills one of them, unless it has ended.
pub(crate) fn stop_tool(leader: Pid) {
    if running().leaders.contains(&leader) {
        let _ = kill_process_group(leader, Signal::KILL);
    }
}

/// A child in its own process group, so that whatever it started ends with it.
pub(crate) struct Group {
    pub child: Child,
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        let mut running = running();
        if !running.takes_more {
            return Err(io::Error::other("the app is about to end"));
        }
        let child = command.process_group(0).spawn()?;
        running.leaders.push(Pid::from_child(&child));
        Ok(Self { child })
    }

    pub fn leader(&self) -> Pid {
        Pid::from_child(&self.child)
    }

    pub fn exit_code(&mut self) -> io::Result<Option<i32>> {
        let mut running = running();
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.leave(&mut running);
        }
        Ok(status.map(|status| status.code().unwrap_or(128)))
    }

    /// Returns when it has ended.
    pub fn kill(&mut self) {
        self.leave(&mut running());
        let _ = kill_process_group(self.leader(), Signal::KILL);
        let _ = self.child.wait();
    }

    fn leave(&self, running: &mut Running) {
        let leader = self.leader();
        running.leaders.retain(|other| *other != leader);
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str, time: u64, bytes: usize) -> (Outcome, Duration) {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        let started = Instant::now();
        let outcome = run(command, &Limits::new(Duration::from_millis(time), bytes));
        (outcome, started.elapsed())
    }

    fn done(code: i32, output: &str) -> Outcome {
        Outcome::Done {
            code,
            output: output.into(),
        }
    }

    #[test]
    fn output_and_exit_code() {
        assert_eq!(shell("printf hello", 5000, 100).0, done(0, "hello"));
        assert_eq!(shell("printf no; exit 3", 5000, 100).0, done(3, "no"));
        assert_eq!(shell("kill -9 $$", 5000, 100).0, done(128, ""));
    }

    #[test]
    fn floods_hangs_and_leftover_children_end() {
        assert_eq!(shell("yes", 5000, 1000).0, Outcome::TooMuchOutput);
        let (outcome, took) = shell("sleep 30 & sleep 30", 200, 100);
        assert_eq!(outcome, Outcome::TimedOut);
        assert!(took < Duration::from_secs(5));
        let (outcome, took) = shell("sleep 30 & printf done", 5000, 100);
        assert_eq!(outcome, done(0, "done"));
        assert!(took < Duration::from_secs(3));
    }

    #[test]
    fn a_program_that_cannot_start_says_why() {
        let run = |path: &str| run(Command::new(path), &Limits::new(Duration::from_secs(1), 1));
        assert_eq!(
            run("/nowhere/tool"),
            Outcome::Failed("it doesn't exist".into())
        );
        assert_eq!(
            run("/etc/hosts"),
            Outcome::Failed("it isn't allowed to run".into())
        );
    }
}
