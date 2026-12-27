//! `whisper-cli` of whisper.cpp, as a program of its own.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::thread::available_parallelism;

use regex::Regex;
use uncut_compat::text::first_units;
use uncut_compat::trouble;
use uncut_media::tools::{FollowError, Reins, follow, tool_environment};

use super::answer::read_answer;
use super::speech::Heard;
use crate::job::AnalysisError;
use crate::messages::{last_lines, pattern};

pub const WHISPER_PROGRAM: &str = "whisper-cli";
pub const NO_WHISPER: &str = if cfg!(target_os = "macos") {
    "whisper.cpp isn't installed. Uncut transcribes speech on this Mac with it: brew install whisper-cpp (then ask again)."
} else {
    "whisper.cpp isn't installed on this server. Uncut transcribes speech with it: put its whisper-cli where PATH finds it (then ask again). Uncut's container has it."
};

const NO_ANSWER: &str =
    "The speech model stopped before it was done. Try again, or choose a smaller model.";

const MOST_THREADS: usize = 8;

static PROGRESS: LazyLock<Regex> = pattern!(r"progress\s*=\s*([0-9]+)%");
static COMPLAINT: LazyLock<Regex> =
    pattern!(r"(?i)error|failed|cannot|can't|unable|invalid|not found");

/// The program and the model it hears with.
#[derive(Clone, Debug)]
pub struct Whisper {
    pub program: PathBuf,
    pub model: PathBuf,
    /// The name of the model, which the transcript tells.
    pub model_id: String,
}

/// A sound to be heard on its own.
pub(super) struct Sound {
    /// 16 kHz mono WAV. The answer is written beside it.
    pub path: PathBuf,
    /// Its length, when the words have to stay within it.
    pub seconds: Option<f64>,
}

impl Sound {
    fn answer(&self) -> PathBuf {
        self.path.with_extension("whisper.json")
    }
}

impl Whisper {
    /// Hears the sounds one after another in one run, so the model is loaded once. Nothing of one
    /// is carried into the next.
    pub(super) fn hear(
        &self,
        sounds: &[Sound],
        language: &str,
        reins: &Reins,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<Heard>, AnalysisError> {
        for sound in sounds {
            remove_if_there(&sound.answer())?;
        }
        let command = self.command(sounds, language);
        let mut begun = 0_usize;
        let ended = follow(command, reins, &mut |_| {}, &mut |line| {
            if line.starts_with("read_audio_data: reading audio data from") {
                begun += 1;
            }
            if let Some(percent) = PROGRESS.captures(line)
                && let Ok(percent) = percent[1].parse::<f64>()
            {
                let done = begun.saturating_sub(1) as f64 + percent / 100.0;
                on_progress((done / sounds.len() as f64).min(1.0));
            }
        });
        let ended = ended.map_err(|error| match error {
            FollowError::TooLong => {
                AnalysisError::failed("The transcription took too long and was stopped.")
            }
            error => error.into(),
        })?;
        let read = |sound: &Sound| {
            let answer =
                fs::read(sound.answer()).map_err(|_| no_answer(ended.code, &ended.messages))?;
            read_answer(&answer, sound.seconds)
        };
        sounds.iter().map(read).collect()
    }

    fn command(&self, sounds: &[Sound], language: &str) -> Command {
        let threads = available_parallelism().map_or(1, usize::from);
        let mut command = Command::new(&self.program);
        command.env_clear().envs(tool_environment(env::vars_os()));
        command.arg("-m").arg(&self.model);
        for sound in sounds {
            command.arg("-f").arg(&sound.path);
            command.arg("-of").arg(sound.path.with_extension("whisper"));
        }
        command.args(["-ojf", "-l", language, "-pp", "-np"]);
        command.args(["-t", &threads.min(MOST_THREADS).to_string()]);
        command
    }
}

/// An older answer beside the sound would pass for this one.
fn remove_if_there(path: &Path) -> Result<(), AnalysisError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(AnalysisError::failed(trouble::sentence(&error)))
        }
        _ => Ok(()),
    }
}

/// whisper says a lot about its model, so its complaints are looked for first.
fn no_answer(code: i32, messages: &str) -> AnalysisError {
    let complaints: Vec<_> = messages
        .lines()
        .map(str::trim)
        .filter(|line| COMPLAINT.is_match(line))
        .collect();
    let last = &complaints[complaints.len().saturating_sub(3)..];
    let mut why = first_units(&last.join(" "), 400);
    if why.is_empty() {
        why = last_lines(messages);
    }
    tracing::warn!("whisper-cli ended with {code}: {why}");
    AnalysisError::failed(NO_ANSWER)
}
