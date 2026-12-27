//! Copies of footage that are played in its place: small ones of files that are heavy to decode,
//! and backwards ones of the parts that reversed clips show. They are named as in the TypeScript
//! app, so that a project keeps those it has.

mod backwards;
mod leftovers;
mod small;

use std::fs::File;
use std::io;
use std::path::Path;
use std::process::Command;

pub use backwards::{BackwardsCopy, BackwardsSource, find_backwards_copy, make_backwards_copy};
pub use leftovers::{CopyFile, CopyFileState, copies_in};
pub use small::{
    Drawer, Makers, SMALL_COPY_BITS, SmallCopy, Weight, copy_time_limit, make_small_copy,
    small_copy_pixels, small_copy_size, weigh,
};

use crate::MediaError;
use crate::tools::{FollowError, Reins, follow};

impl From<FollowError> for MediaError {
    fn from(error: FollowError) -> Self {
        match error {
            FollowError::Cancelled => Self::Cancelled,
            FollowError::TooLong => Self::Stalled("ffmpeg"),
            FollowError::Broken(why) => Self::Encoder(why),
        }
    }
}

/// Runs an `ffmpeg` that was told `-progress pipe:1`, and tells the seconds it has written.
fn run_telling(
    command: Command,
    reins: &Reins,
    on_seconds: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let mut partial = String::new();
    let mut read = |bytes: &[u8]| {
        partial.push_str(&String::from_utf8_lossy(bytes));
        while let Some(end) = partial.find('\n') {
            let line: String = partial.drain(..=end).collect();
            let written = line.trim().strip_prefix("out_time_us=");
            if let Some(micros) = written.and_then(|micros| micros.parse::<f64>().ok()) {
                on_seconds(micros / 1e6);
            }
        }
    };
    let ended = follow(command, reins, &mut read, &mut |_| {})?;
    match ended.code {
        0 => Ok(()),
        _ => Err(MediaError::Encoder(last_words(&ended.messages))),
    }
}

/// The last two lines, which say why it gave up.
fn last_words(messages: &str) -> String {
    const MOST: usize = 400;
    let lines: Vec<_> = messages.trim().lines().collect();
    let last = lines[lines.len().saturating_sub(2)..].join(" ");
    last.chars().take(MOST).collect()
}

/// Before a file gets its name: after a power cut the name must not stand for half of it.
fn keep_on_disk(finished: &Path) -> io::Result<()> {
    File::open(finished)?.sync_all()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::Cancel;
    use crate::tools::Hold;

    fn reins() -> Reins {
        Reins {
            cancel: Cancel::default(),
            hold: Hold::default(),
            limit: Duration::from_secs(10),
        }
    }

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn progress_is_read_across_pieces_of_a_line() {
        let script = "printf 'out_time_us=15'; sleep 0.2; printf '00000\nout_time_us=N/A\nspeed=2x\nout_time_us=2000000\n'";
        let mut told = Vec::new();
        run_telling(shell(script), &reins(), &mut |seconds| told.push(seconds)).unwrap();
        assert_eq!(told, [1.5, 2.0]);
    }

    #[test]
    fn a_failure_says_the_last_two_lines() {
        let script = "printf 'one\ntwo\nthree\n' >&2; exit 3";
        let failed = run_telling(shell(script), &reins(), &mut |_| {});
        assert_eq!(failed, Err(MediaError::Encoder("two three".into())));
    }
}
