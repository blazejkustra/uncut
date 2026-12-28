//! One JSON-RPC message a line. Nothing else of this program, or of one that it starts, reaches the
//! agent's end: stdin is empty and stdout is stderr for them.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use rustix::io::{FdFlags, dup, dup2, fcntl_setfd};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::owner::Owner;

const STDIN: RawFd = 0;
const STDOUT: RawFd = 1;
const LONGEST_LINE: u64 = 32 * 1024 * 1024;
const NO_JSON: i32 = -32700;
const NO_MESSAGE: i32 = -32600;

pub(super) struct Lines {
    from_agent: OwnedFd,
    to_agent: OwnedFd,
}

impl Lines {
    pub fn take() -> io::Result<Self> {
        let lines = Self {
            from_agent: own(io::stdin().as_fd())?,
            to_agent: own(io::stdout().as_fd())?,
        };
        put_in_place_of(STDIN, File::open("/dev/null")?.as_fd())?;
        put_in_place_of(STDOUT, io::stderr().as_fd())?;
        Ok(lines)
    }

    /// Ends when the agent's end is closed.
    pub async fn serve(self, owner: Arc<Owner>, last_answers: Duration) {
        let mut messages = read_lines(self.from_agent);
        let answers = write_lines(self.to_agent);
        let mut at_work = JoinSet::new();
        loop {
            let line = tokio::select! {
                line = messages.recv() => line,
                Some(_) = at_work.join_next() => continue,
            };
            let Some(line) = line else { break };
            let (owner, answers) = (Arc::clone(&owner), answers.clone());
            at_work.spawn(async move {
                let answer = match message_of(&line) {
                    Ok(message) => owner.answer(message).await,
                    Err(refusal) => Some(refusal),
                };
                if let Some(answer) = answer {
                    let _ = answers.send(answer.to_string());
                }
            });
        }
        let the_rest = async { while at_work.join_next().await.is_some() {} };
        let _ = timeout(last_answers, the_rest).await;
    }
}

/// One that the programs started from here don't get.
fn own(fd: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    let own = dup(fd)?;
    fcntl_setfd(&own, FdFlags::CLOEXEC)?;
    Ok(own)
}

fn put_in_place_of(place: RawFd, fd: BorrowedFd<'_>) -> io::Result<()> {
    // SAFETY: stdin and stdout are open for as long as the program runs, and this never closes them.
    let mut place = ManuallyDrop::new(unsafe { OwnedFd::from_raw_fd(place) });
    Ok(dup2(fd, &mut place)?)
}

fn message_of(line: &[u8]) -> Result<Value, Value> {
    let refusal = |code: i32, why: &str| json!({ "jsonrpc": "2.0", "id": null, "error": { "code": code, "message": why } });
    match serde_json::from_slice(line) {
        Ok(message @ Value::Object(_)) => Ok(message),
        Ok(_) => Err(refusal(NO_MESSAGE, "Send one JSON-RPC message a line.")),
        Err(_) => Err(refusal(NO_JSON, "This line isn't JSON.")),
    }
}

fn read_lines(from: OwnedFd) -> UnboundedReceiver<Vec<u8>> {
    let (tell, lines) = unbounded_channel();
    thread::spawn(move || {
        let mut from = BufReader::new(File::from(from));
        loop {
            let mut line = Vec::new();
            let mut limited = io::Read::take(&mut from, LONGEST_LINE);
            match limited.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) if line.trim_ascii().is_empty() => {}
                Ok(_) => {
                    if tell.send(line).is_err() {
                        return;
                    }
                }
            }
        }
    });
    lines
}

fn write_lines(to: OwnedFd) -> Sender<String> {
    let (answers, waiting) = std::sync::mpsc::channel::<String>();
    thread::spawn(move || {
        let mut to = File::from(to);
        for answer in waiting {
            if to.write_all(format!("{answer}\n").as_bytes()).is_err() {
                return;
            }
        }
    });
    answers
}
