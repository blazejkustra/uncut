//! Subtitles that players can turn on and off, added to a finished video without encoding it again.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::sink::problem_in;
use crate::MediaError;
use crate::tools::{AS_MP4, Group, Tools};

const EXIT_CHECK: Duration = Duration::from_millis(5);

pub struct SoftSubtitles {
    /// A file in the SRT format.
    pub srt: PathBuf,
    /// ISO 639-2.
    pub language: String,
    /// Players show them without being asked.
    pub is_shown: bool,
}

/// Copies `video` to `to` with one more track for each language. Blocks.
pub fn add_subtitles(
    video: &Path,
    subtitles: &[SoftSubtitles],
    to: &Path,
    tools: &Tools,
) -> Result<(), MediaError> {
    let is_quicktime = to.extension().is_some_and(|extension| extension == "mov");
    let mut command = tools.ffmpeg_writing()?;
    command
        .args(["-protocol_whitelist", "file", "-i"])
        .arg(video);
    for track in subtitles {
        command.args(["-protocol_whitelist", "file", "-f", "srt", "-i"]);
        command.arg(&track.srt);
    }
    command.args(["-map", "0"]);
    for input in 1..=subtitles.len() {
        command.args(["-map", &format!("{input}:s:0")]);
    }
    command.args(["-c", "copy", "-c:s", "mov_text"]);
    for (index, track) in subtitles.iter().enumerate() {
        let language = format!("language={}", track.language);
        command.args([&format!("-metadata:s:s:{index}"), &language]);
        command.arg(format!("-disposition:s:{index}"));
        command.arg(if track.is_shown { "default" } else { "0" });
    }
    command.args(if is_quicktime {
        "-movflags +faststart+write_colr -f mov".split(' ')
    } else {
        AS_MP4.split(' ')
    });
    command.arg(to);
    command.stdin(std::process::Stdio::null());
    command.stdout(std::process::Stdio::null());
    command.stderr(std::process::Stdio::piped());
    let mut group = Group::spawn(&mut command)?;
    let messages = group.child.stderr.take();
    let messages = messages.map(super::sink::read_messages);
    let code = loop {
        if let Some(code) = group.exit_code()? {
            break code;
        }
        std::thread::sleep(EXIT_CHECK);
    };
    if code == 0 {
        return Ok(());
    }
    Err(problem_in(&messages.unwrap_or_default(), code))
}
