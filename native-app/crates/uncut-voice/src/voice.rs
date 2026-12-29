use serde::{Deserialize, Serialize};

use crate::error::{Result, refused};

pub const SAMPLE_RATE: u32 = 24_000;
pub const FRAMES_PER_SECOND: usize = 25;
pub(crate) const CODEBOOKS: usize = 8;
/// How many sounds a codebook has.
pub(crate) const SOUNDS: u32 = 1024;
const SHORTEST: usize = 3 * FRAMES_PER_SECOND;

/// A voice as Reverb's own preset files keep it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Voice {
    pub language: String,
    /// What the recording says.
    pub transcript: String,
    pub frames: usize,
    /// How many of the frames set the pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_frames: Option<usize>,
    /// Each codebook's frames, one codebook after the other.
    pub codes: Vec<u32>,
}

impl Voice {
    pub(crate) fn check(&self) -> Result<()> {
        let is_whole = self.codes.len() == CODEBOOKS * self.frames
            && self.codes.iter().all(|code| *code < SOUNDS)
            && !self.transcript.trim().is_empty();
        if !is_whole {
            return refused("That voice's file is damaged. Clone the voice again.");
        }
        if self.frames < SHORTEST {
            return refused("That voice's sample is shorter than the 3 s it needs.");
        }
        Ok(())
    }

    pub(crate) fn pace(&self) -> usize {
        let spoken = self.speech_frames.unwrap_or(self.frames);
        spoken.clamp(1, self.frames)
    }
}
