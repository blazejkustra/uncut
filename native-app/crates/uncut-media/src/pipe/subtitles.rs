//! Subtitles that players can turn on and off, added to a finished video without encoding it again.

use std::path::Path;
use std::time::Duration;

use super::sink::problem_in;
use crate::MediaError;
use crate::tools::{Group, Tools};

const EXIT_CHECK: Duration = Duration::from_millis(5);

pub struct SoftSubtitles<'a> {
    /// A file in the SRT format.
    pub srt: &'a Path,
    /// ISO 639-2.
    pub language: &'a str,
    /// Players show them without being asked.
    pub is_shown: bool,
}

/// Copies `video` to `to` with one more track. Blocks.
pub fn add_subtitles(
    video: &Path,
    subtitles: &SoftSubtitles,
    to: &Path,
    tools: &Tools,
) -> Result<(), MediaError> {
    let is_quicktime = to.extension().is_some_and(|extension| extension == "mov");
    let mut command = tools.ffmpeg_writing()?;
    command
        .args(["-protocol_whitelist", "file", "-i"])
        .arg(video);
    command.args(["-protocol_whitelist", "file", "-f", "srt", "-i"]);
    command.arg(subtitles.srt);
    command.args([
        "-map", "0", "-map", "1:s:0", "-c", "copy", "-c:s", "mov_text",
    ]);
    let language = format!("language={}", subtitles.language);
    command.args(["-metadata:s:s:0", &language, "-disposition:s:0"]);
    command.arg(if subtitles.is_shown { "default" } else { "0" });
    command.args(if is_quicktime {
        ["-movflags", "+faststart+write_colr", "-f", "mov"]
    } else {
        ["-movflags", "+faststart", "-f", "mp4"]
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
