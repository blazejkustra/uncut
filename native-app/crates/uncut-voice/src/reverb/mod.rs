//! Reverb: it fills in the masked codes of a text's sound, a few more each time it looks.

mod backbone;
mod sampler;
mod text;

use std::path::Path;

pub(crate) use self::text::{estimate, speech_frames, split, without_brackets, without_silence};

use self::backbone::{Backbone, Books};
use self::sampler::{Random, commit, fill_first, fill_rest};
use self::text::prompt;
use crate::error::{Result, VoiceError};
use crate::place::Place;
use crate::voice::{CODEBOOKS, SOUNDS, Voice};

/// The code of a frame that isn't known yet.
const MASK: u32 = SOUNDS;
const STEPS: usize = 8;

pub(crate) struct Reverb {
    backbone: Backbone,
    tokenizer: tokenizers::Tokenizer,
}

impl Reverb {
    pub fn load(
        model: &Path,
        tokenizer: &Path,
        place: &Place,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Self> {
        let tokenizer = tokenizers::Tokenizer::from_file(tokenizer);
        let tokenizer = tokenizer
            .map_err(|error| VoiceError::Unusable(format!("its words can't be read: {error}")))?;
        Ok(Self {
            backbone: Backbone::load(model, place, progress)?,
            tokenizer,
        })
    }

    /// The codes of `text` in the voice, one codebook after the other. `voice.transcript` is
    /// written as it is read aloud, and so is the text.
    pub fn codes(&self, text: &str, voice: &Voice, language: &str, seed: u32) -> Result<Vec<u32>> {
        let prompt = prompt(language, &voice.transcript, text);
        let encoded = self.tokenizer.encode(prompt, false);
        let encoded = encoded
            .map_err(|error| VoiceError::Unusable(format!("its words don't work: {error}")))?;
        let frames = estimate(text, &voice.transcript, voice.pace()).max(2);
        let reading = self
            .backbone
            .read(encoded.get_ids(), &voice.codes, voice.frames, frames)?;
        let mut codes = vec![MASK; CODEBOOKS * frames];
        let mut random = Random::new(seed);
        for step in 0..STEPS {
            let guess = reading.guess(&codes, Books::Coarse, None)?;
            commit(&mut codes, frames, &guess, step, STEPS, &mut random);
        }
        let first = reading.logits(&codes, Books::Fine)?;
        fill_first(
            &mut codes,
            frames,
            &reading.best(&first, Books::Fine, None)?,
        );
        let second = reading.logits(&codes, Books::Fine)?;
        let second = reading.best(&second, Books::Fine, Some(&first))?;
        fill_rest(&mut codes, frames, &second);
        Ok(codes)
    }
}
