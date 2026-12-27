use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Result, refused};
use crate::higgs::{Decoder, Encoder};
use crate::place::Place;
use crate::reverb::{Reverb, estimate, speech_frames, split, without_brackets, without_silence};
use crate::spoken::spoken;
use crate::voice::{FRAMES_PER_SECOND, SAMPLE_RATE, Voice};

/// Between two pieces of a long text.
const PAUSE: usize = SAMPLE_RATE as usize / 5;
/// A sentence can't be divided, and a longer one needs too much memory.
const LONGEST_SENTENCE: usize = 90 * FRAMES_PER_SECOND;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ModelFiles {
    pub model: PathBuf,
    pub codec: PathBuf,
    pub tokenizer: PathBuf,
}

/// Reads texts aloud.
pub struct Speaker {
    reverb: Reverb,
    decoder: Decoder,
}

impl Speaker {
    /// `progress` hears how much of the model is loaded, from 0 to 1.
    pub fn load(files: &ModelFiles, place: &Place, progress: &mut dyn FnMut(f64)) -> Result<Self> {
        Ok(Self {
            decoder: Decoder::load(&files.codec, place)?,
            reverb: Reverb::load(&files.model, &files.tokenizer, place, progress)?,
        })
    }

    /// The text in the voice, at `SAMPLE_RATE`. The same seed gives the same take. `progress` hears
    /// how much is read.
    pub fn speak(
        &self,
        text: &str,
        voice: &Voice,
        language: &str,
        seed: u32,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<f32>> {
        voice.check()?;
        let texts = [(text, language), (&*voice.transcript, &*voice.language)];
        let [text, transcript] = spoken(texts)?;
        let text = without_brackets(&text);
        if text.is_empty() {
            return refused("There is nothing to read in that text.");
        }
        let voice = Voice {
            transcript,
            ..voice.clone()
        };
        let pieces = split(&text, &voice);
        let length = |piece: &String| estimate(piece, &voice.transcript, voice.frames);
        if pieces.iter().any(|piece| length(piece) > LONGEST_SENTENCE) {
            return refused(
                "One sentence is too long to read in one go. Divide it with a full stop.",
            );
        }
        let mut sound = Vec::new();
        for (index, piece) in pieces.iter().enumerate() {
            let seed = seed.wrapping_add(index as u32);
            let codes = self.reverb.codes(piece, &voice, language, seed)?;
            if index > 0 {
                sound.resize(sound.len() + PAUSE, 0.0);
            }
            sound.extend_from_slice(without_silence(&self.decoder.sound(&codes)?));
            progress((index + 1) as f64 / pieces.len() as f64);
        }
        Ok(sound)
    }
}

/// Makes voices out of recordings.
pub struct VoiceMaker(Encoder);

impl VoiceMaker {
    pub fn load(codec: &std::path::Path, place: &Place) -> Result<Self> {
        Ok(Self(Encoder::load(codec, place)?))
    }

    /// The voice of a recording at `SAMPLE_RATE` that says `transcript`.
    pub fn learn(&self, recording: &[f32], transcript: &str, language: &str) -> Result<Voice> {
        let (codes, frames) = self.0.codes(recording)?;
        let mut whole = recording.to_vec();
        whole.resize(frames * SAMPLE_RATE as usize / FRAMES_PER_SECOND, 0.0);
        let voice = Voice {
            language: language.to_owned(),
            transcript: transcript.trim().to_owned(),
            frames,
            speech_frames: Some(speech_frames(&whole, frames)),
            codes,
        };
        voice.check()?;
        Ok(voice)
    }
}
