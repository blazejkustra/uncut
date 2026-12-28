//! One JSON-RPC message a line. Nothing else of this program, or of one that it starts, reaches the
//! agent's end: stdin is empty and stdout is stderr for them.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use rustix::io::{FdFlags, dup, dup2, fcntl_setfd};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::outside::calls::Calls;

const STDIN: RawFd = 0;
const STDOUT: RawFd = 1;
const LONGEST_LINE: usize = 32 * 1024 * 1024;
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

    /// Ends when the agent's end is closed, and with it the calls that still run.
    pub async fn serve(self, calls: Arc<Calls>, last_answers: Duration) {
        let mut messages = read_lines(self.from_agent);
        let answers = write_lines(self.to_agent);
        let mut at_work = JoinSet::new();
        loop {
            let line = tokio::select! {
                line = messages.recv() => line,
                Some(_) = at_work.join_next() => continue,
            };
            let Some(line) = line else { break };
            let answering = match message_of(line) {
                Ok(message) => calls.answer(message),
                Err(refusal) => Box::pin(async { Some(refusal) }),
            };
            let answers = answers.clone();
            at_work.spawn(async move {
                if let Some(answer) = answering.await {
                    let _ = answers.send(answer.to_string());
                }
            });
        }
        let the_rest = async { while at_work.join_next().await.is_some() {} };
        let _ = timeout(last_answers, the_rest).await;
        calls.end();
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

#[derive(Debug, PartialEq)]
enum Line {
    Whole(Vec<u8>),
    /// With the id of the message, as far as it can be read.
    TooLong(Value),
}

#[derive(Default, Deserialize)]
struct OnlyId {
    #[serde(default)]
    id: Value,
}

fn message_of(line: Line) -> Result<Value, Value> {
    let refusal = |id: Value, code: i32, why: &str| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why } });
    let line = match line {
        Line::Whole(line) => line,
        Line::TooLong(id) => {
            let why = "This message is longer than 32 MB. Send less at once.";
            return Err(refusal(id, NO_MESSAGE, why));
        }
    };
    match serde_json::from_slice(&line) {
        Ok(message @ Value::Object(_)) => Ok(message),
        Ok(_) => {
            let why = "Send one JSON-RPC message a line.";
            Err(refusal(Value::Null, NO_MESSAGE, why))
        }
        Err(_) => Err(refusal(Value::Null, NO_JSON, "This line isn't JSON.")),
    }
}

/// The bytes up to the end of a line, which is taken too.
struct RestOfLine<'a, R> {
    from: &'a mut R,
    is_over: bool,
}

impl<R: BufRead> Read for RestOfLine<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.is_over {
            return Ok(0);
        }
        let there = self.from.fill_buf()?;
        let there = &there[..there.len().min(into.len())];
        let end = there.iter().position(|byte| *byte == b'\n');
        let count = end.unwrap_or(there.len());
        into[..count].copy_from_slice(&there[..count]);
        self.is_over = end.is_some() || count == 0;
        self.from.consume(count + usize::from(end.is_some()));
        Ok(count)
    }
}

/// None at the end.
fn next_line(from: &mut impl BufRead, longest: usize) -> io::Result<Option<Line>> {
    if from.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut rest = RestOfLine {
        from,
        is_over: false,
    };
    let mut line = Vec::new();
    rest.by_ref()
        .take(longest as u64 + 1)
        .read_to_end(&mut line)?;
    if line.len() <= longest {
        return Ok(Some(Line::Whole(line)));
    }
    let message = serde_json::from_reader(line.as_slice().chain(rest.by_ref()));
    io::copy(&mut rest, &mut io::sink())?;
    let OnlyId { id } = message.unwrap_or_default();
    Ok(Some(Line::TooLong(id)))
}

fn read_lines(from: OwnedFd) -> UnboundedReceiver<Line> {
    let (tell, lines) = unbounded_channel();
    thread::spawn(move || {
        let mut from = BufReader::new(File::from(from));
        while let Ok(Some(line)) = next_line(&mut from, LONGEST_LINE) {
            let is_empty = matches!(&line, Line::Whole(line) if line.trim_ascii().is_empty());
            if !is_empty && tell.send(line).is_err() {
                return;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_is_too_long_is_left_out_and_its_id_is_known() {
        let long = "x".repeat(40);
        let lines =
            format!("{{\"id\":1}}\n{{\"params\":\"{long}\",\"id\":2}}\n\n{{{long}\n{{\"id\":3}}");
        let mut from = lines.as_bytes();
        let mut next = || next_line(&mut from, 20).unwrap();
        let whole = |text: &str| Some(Line::Whole(text.into()));
        assert_eq!(next(), whole("{\"id\":1}"));
        assert_eq!(next(), Some(Line::TooLong(json!(2))));
        assert_eq!(next(), whole(""));
        assert_eq!(next(), Some(Line::TooLong(Value::Null)));
        assert_eq!(next(), whole("{\"id\":3}"));
        assert_eq!(next(), None);
    }
}
