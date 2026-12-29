//! What the process with the model is asked, and what it answers a line at a time. The model's
//! memory goes back with the process.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uncut_media::Cancel;
use uncut_media::tools::{FollowError, Hold, Reins, Tools, follow};

use super::NoVoice;

pub(super) const ARGUMENT: &str = "voice-worker";
const LONGEST: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct ModelPaths {
    pub model: PathBuf,
    pub codec: PathBuf,
    pub tokenizer: PathBuf,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Order {
    /// Reads a text aloud into a WAV file.
    Speak {
        files: ModelPaths,
        voice: PathBuf,
        text: String,
        language: String,
        out: PathBuf,
    },
    /// Makes a voice of raw samples.
    Learn {
        codec: PathBuf,
        recording: PathBuf,
        transcript: String,
        language: String,
        out: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Told {
    /// From 0 to 1.
    Loading(f64),
    Reading(f64),
    /// The length of what it read.
    Done(f64),
    Failed(String),
}

/// Has another process do the work, and tells how far it is. Gives the seconds it read. Blocks.
pub(super) fn follow_order(
    (tools, program): (&Tools, &Path),
    order: &Order,
    cancel: &Cancel,
    status: &mut dyn FnMut(String),
) -> Result<f64, NoVoice> {
    let failed = |error: &dyn std::fmt::Display| NoVoice::Failed(error.to_string());
    let order = serde_json::to_string(order).map_err(|error| failed(&error))?;
    let mut command = tools
        .other_program(program)
        .map_err(|error| failed(&error))?;
    command.arg(ARGUMENT).arg(order);

    let mut last = None;
    let mut hear = |line: &str| match serde_json::from_str(line) {
        Ok(Told::Loading(share)) => status(format!(
            "Loading the voice model, {}%",
            (10.0 * share).floor() * 10.0
        )),
        Ok(Told::Reading(share)) if share > 0.0 => {
            status(format!("Reading the script, {}%", (100.0 * share).floor()));
        }
        Ok(Told::Reading(_)) => status("Reading the script…".to_owned()),
        Ok(told) => last = Some(told),
        Err(_) => {}
    };
    let mut partial = Vec::new();
    let mut read = |bytes: &[u8]| {
        partial.extend_from_slice(bytes);
        while let Some(end) = partial.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = partial.drain(..=end).collect();
            hear(&String::from_utf8_lossy(&line));
        }
    };
    let reins = Reins {
        cancel: cancel.clone(),
        hold: Hold::default(),
        limit: LONGEST,
    };
    let ended = follow(command, &reins, &mut read, &mut |_| {}).map_err(|error| match error {
        FollowError::Cancelled => NoVoice::Cancelled,
        FollowError::TooLong => failed(&"The voice model took far too long and was stopped."),
        FollowError::Broken(why) => failed(&why),
    })?;
    match last {
        Some(Told::Done(seconds)) => Ok(seconds),
        Some(Told::Failed(why)) => Err(NoVoice::Failed(why)),
        _ => {
            tracing::warn!("the voice ended with {}: {}", ended.code, ended.messages);
            Err(failed(&"The voice model stopped unexpectedly. Try again."))
        }
    }
}
