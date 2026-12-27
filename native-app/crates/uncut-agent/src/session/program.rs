//! An agent's program while it runs: lines in, lines out, and its end.

use std::io;
use std::pin::Pin;
use std::process::Stdio;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use uncut_compat::json::stringify;

use crate::process::{Group, GroupId};

/// Lines that wait to be written. A program that reads none of them is stuck.
const MOST_WAITING: usize = 64;
/// A line with pictures is long. This is longer than any.
const LONGEST_LINE: u64 = 64 << 20;
const KEPT_ERRORS: usize = 4000;

#[derive(Debug)]
pub enum Heard {
    Line(String),
    Ended(Ending),
}

#[derive(Debug, Default)]
pub struct Ending {
    pub code: Option<i32>,
    /// The end of what it wrote to stderr.
    pub errors: String,
}

/// Takes what is heard. The program waits while this does.
pub type Listener = Box<dyn Fn(Heard) -> Told + Send + Sync>;
pub type Told = Pin<Box<dyn Future<Output = ()> + Send>>;

#[derive(Debug)]
pub struct Program {
    /// None once its input was closed.
    input: Option<mpsc::Sender<String>>,
    group: GroupId,
}

impl Program {
    pub fn start(runtime: &Handle, command: &mut Command, listener: Listener) -> io::Result<Self> {
        let _runtime = runtime.enter();
        let pipes = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut group = Group::start(pipes)?;
        let id = group.id();
        let (input, lines) = mpsc::channel(MOST_WAITING);
        if let Some(stdin) = group.child().stdin.take() {
            runtime.spawn(write(stdin, lines, id));
        }
        runtime.spawn(follow(group, listener));
        Ok(Self {
            input: Some(input),
            group: id,
        })
    }

    /// False when it can't be told: it doesn't read, or it is closing.
    pub fn say(&self, message: &Value) -> bool {
        let input = self.input.as_ref();
        input.is_some_and(|input| input.try_send(stringify(message) + "\n").is_ok())
    }

    pub fn is_listening(&self) -> bool {
        self.input.as_ref().is_some_and(|input| !input.is_closed())
    }

    /// It ends by itself when it has nothing left to do.
    pub fn close_input(&mut self) {
        self.input = None;
    }

    pub fn group(&self) -> GroupId {
        self.group
    }
}

/// A program that stopped reading is ended, so that its message can go to another one.
async fn write(mut stdin: ChildStdin, mut lines: mpsc::Receiver<String>, id: GroupId) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            id.kill();
            return;
        }
    }
}

async fn follow(mut group: Group, listener: Listener) {
    let id = group.id();
    let child = group.child();
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let lines = async {
        if let Some(stdout) = stdout {
            read_lines(stdout, &listener, id).await;
        }
    };
    let (code, (), errors) = tokio::join!(end_of(child, id), lines, last_of(stderr));
    listener(Heard::Ended(Ending { code, errors })).await;
}

/// What the program started may hold its output open, so it goes with the program.
async fn end_of(child: &mut Child, id: GroupId) -> Option<i32> {
    let status = child.wait().await;
    id.kill();
    status.ok()?.code()
}

async fn read_lines(stdout: impl AsyncRead + Unpin, listener: &Listener, id: GroupId) {
    let mut stdout = BufReader::new(stdout);
    loop {
        let mut line = Vec::new();
        let read = (&mut stdout)
            .take(LONGEST_LINE)
            .read_until(b'\n', &mut line)
            .await;
        if !matches!(read, Ok(length) if length > 0) {
            return;
        }
        if line.len() as u64 >= LONGEST_LINE {
            tracing::warn!("an agent wrote a line that is too long");
            id.kill();
            return;
        }
        let line = String::from_utf8_lossy(&line);
        if !line.trim().is_empty() {
            listener(Heard::Line(line.trim().to_string())).await;
        }
    }
}

async fn last_of(stderr: Option<impl AsyncRead + Unpin>) -> String {
    let mut kept = Vec::new();
    let mut read = [0; 4096];
    let Some(mut stderr) = stderr else {
        return String::new();
    };
    while let Ok(length) = stderr.read(&mut read).await
        && length > 0
    {
        kept.extend_from_slice(&read[..length]);
        kept.drain(..kept.len().saturating_sub(KEPT_ERRORS));
    }
    String::from_utf8_lossy(&kept).into_owned()
}
