use std::io::{self, Read};
use std::os::fd::AsFd;
use std::process::{ChildStderr, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::run::Group;
use crate::MediaError;
use uncut_compat::trouble;

const CHUNK: usize = 64 * 1024;
const STOP_CHECK: Duration = Duration::from_millis(20);
const SILENCE: Duration = Duration::from_secs(20);
const MAX_MESSAGES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ready {
    Nothing,
    First,
    Second,
}

/// Waits until one of at most two pipes has bytes or has ended.
pub(super) fn wait_readable(pipes: &[&dyn AsFdObject], limit: Duration) -> io::Result<Ready> {
    let limit = Timespec {
        tv_sec: limit.as_secs() as i64,
        tv_nsec: limit.subsec_nanos().into(),
    };
    let mut waiting: Vec<PollFd> = pipes
        .iter()
        .map(|pipe| PollFd::from_borrowed_fd(pipe.fd(), PollFlags::IN))
        .collect();
    match poll(&mut waiting, Some(&limit)) {
        Ok(_) | Err(rustix::io::Errno::INTR) => {}
        Err(error) => return Err(error.into()),
    }
    let ready = waiting.iter().position(|pipe| !pipe.revents().is_empty());
    Ok(match ready {
        None => Ready::Nothing,
        Some(0) => Ready::First,
        Some(_) => Ready::Second,
    })
}

pub(super) trait AsFdObject {
    fn fd(&self) -> std::os::fd::BorrowedFd<'_>;
}

impl<T: AsFd> AsFdObject for T {
    fn fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.as_fd()
    }
}

/// Appends what one read gives and says how much it was; 0 is the end.
pub(super) fn read_some(pipe: &mut impl Read, output: &mut Vec<u8>) -> io::Result<usize> {
    let before = output.len();
    output.resize(before + CHUNK, 0);
    let count = loop {
        match pipe.read(&mut output[before..]) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            result => break result,
        }
    };
    output.truncate(before + *count.as_ref().unwrap_or(&0));
    count
}

/// How a request for bytes ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Whole,
    /// The tool has printed everything. This many bytes of the request arrived.
    End(usize),
    /// The caller asked to stop. The bytes that arrived stay for the next request.
    Stopped,
}

/// A running tool whose output is read piece by piece. Dropping it stops the tool.
pub struct ToolStream {
    group: Group,
    output: Option<ChildStdout>,
    messages: Option<ChildStderr>,
    pending: Vec<u8>,
    consumed: usize,
    printed: Vec<u8>,
}

impl ToolStream {
    pub fn start(mut command: Command) -> Result<Self, MediaError> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut group = Group::spawn(&mut command).map_err(|error| {
            MediaError::Decoder(format!("ffmpeg can't start: {}", trouble::reason(&error)))
        })?;
        Ok(Self {
            output: group.child.stdout.take(),
            messages: group.child.stderr.take(),
            group,
            pending: Vec::new(),
            consumed: 0,
            printed: Vec::new(),
        })
    }

    /// Fills `buffer`, unless the output ends or `stop` says so first.
    pub fn read(
        &mut self,
        buffer: &mut [u8],
        stop: &dyn Fn() -> bool,
    ) -> Result<Piece, MediaError> {
        let mut heard = Instant::now();
        while self.available() < buffer.len() {
            if stop() {
                return Ok(Piece::Stopped);
            }
            let Some(output) = &self.output else {
                let count = self.available();
                buffer[..count].copy_from_slice(&self.pending[self.consumed..]);
                self.consumed = self.pending.len();
                return Ok(Piece::End(count));
            };
            let ready = match &self.messages {
                Some(messages) => wait_readable(&[output, messages], STOP_CHECK)?,
                None => wait_readable(&[output], STOP_CHECK)?,
            };
            match ready {
                Ready::First => self.read_output()?,
                Ready::Second => self.read_messages()?,
                Ready::Nothing if heard.elapsed() > SILENCE => {
                    return Err(MediaError::Stalled("ffmpeg"));
                }
                Ready::Nothing => continue,
            }
            heard = Instant::now();
        }
        let end = self.consumed + buffer.len();
        buffer.copy_from_slice(&self.pending[self.consumed..end]);
        self.consumed = end;
        Ok(Piece::Whole)
    }

    /// Reads what the tool has said so far, and hands over the text not taken before.
    pub fn take_messages(&mut self) -> Result<String, MediaError> {
        while let Some(messages) = &self.messages
            && wait_readable(&[messages], Duration::ZERO)? != Ready::Nothing
        {
            self.read_messages()?;
        }
        Ok(String::from_utf8_lossy(&std::mem::take(&mut self.printed)).into_owned())
    }

    /// Whether the tool ended with an error. Call it after the end of the output.
    pub fn failed(&mut self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match self.group.exit_code() {
                Ok(Some(code)) => return code != 0,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                _ => return true,
            }
        }
    }

    fn available(&self) -> usize {
        self.pending.len() - self.consumed
    }

    fn read_output(&mut self) -> io::Result<()> {
        if self.consumed > 0 {
            self.pending.drain(..self.consumed);
            self.consumed = 0;
        }
        if let Some(output) = &mut self.output
            && read_some(output, &mut self.pending)? == 0
        {
            self.output = None;
        }
        Ok(())
    }

    fn read_messages(&mut self) -> io::Result<()> {
        if let Some(messages) = &mut self.messages
            && read_some(messages, &mut self.printed)? == 0
        {
            self.messages = None;
        }
        let excess = self.printed.len().saturating_sub(MAX_MESSAGES);
        self.printed.drain(..excess);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(script: &str) -> ToolStream {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        ToolStream::start(command).unwrap()
    }

    #[test]
    fn pieces_messages_and_the_end() {
        let mut stream = stream("printf abcdef; printf oops >&2; exit 4");
        let mut buffer = [0; 4];
        assert_eq!(stream.read(&mut buffer, &|| false), Ok(Piece::Whole));
        assert_eq!(&buffer, b"abcd");
        assert_eq!(stream.read(&mut buffer, &|| false), Ok(Piece::End(2)));
        assert_eq!(&buffer[..2], b"ef");
        assert!(stream.failed());
        assert_eq!(stream.take_messages().unwrap(), "oops");
    }

    #[test]
    fn a_stopped_request_keeps_its_bytes() {
        let mut stream = stream("printf ab; sleep 0.2; printf cd; sleep 30");
        let started = Instant::now();
        let mut buffer = [0; 4];
        let early = || started.elapsed() > Duration::from_millis(60);
        assert_eq!(stream.read(&mut buffer, &early), Ok(Piece::Stopped));
        assert_eq!(stream.read(&mut buffer, &|| false), Ok(Piece::Whole));
        assert_eq!(&buffer, b"abcd");
        drop(stream);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
