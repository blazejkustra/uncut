use std::sync::OnceLock;

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::round;

/// Speech lies within this many dB of the loud parts of a recording.
const SPEECH_RANGE_DB: f64 = 25.0;
/// And at least this far over its quiet parts.
const ABOVE_FLOOR_DB: f64 = 10.0;

/// A voice in a recording, with its breaths left out, lies within this many dB of the loud parts.
const VOICE_RANGE_DB: f64 = 28.0;
/// A shorter quiet is a stop inside a word, and a shorter sound a click.
const STOP_SECONDS: f64 = 0.1;
const CLICK_SECONDS: f64 = 0.06;

/// The loudness of a file over time, from the analysis.
#[derive(Clone, Debug)]
pub struct Envelope {
    /// Windows per second.
    pub rate: f64,
    /// The level of each window in dBFS. Empty for a file without sound.
    pub db: Vec<f32>,
    speech_threshold: OnceLock<f64>,
    voices: OnceLock<Vec<(f64, f64)>>,
}

impl Envelope {
    pub fn new(rate: f64, db: Vec<f32>) -> Self {
        Self {
            rate,
            db,
            speech_threshold: OnceLock::new(),
            voices: OnceLock::new(),
        }
    }

    /// The level from which a window counts as speech.
    pub fn speech_threshold(&self) -> f64 {
        *self.speech_threshold.get_or_init(|| {
            let mut sorted = self.db.clone();
            sorted.sort_by(f32::total_cmp);
            let level_above = |share: f64| {
                let index = (sorted.len() as f64 * share).floor() as usize;
                sorted
                    .get(index)
                    .map_or(f64::NEG_INFINITY, |db| f64::from(*db))
            };
            f64::max(
                level_above(0.9) - SPEECH_RANGE_DB,
                level_above(0.1) + ABOVE_FLOOR_DB,
            )
        })
    }

    /// What is quieter than this is a pause, by the quiet and the loud parts of this recording.
    fn quiet_level(&self) -> f64 {
        let mut sorted = self.db.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |share: f64| f64::from(sorted[((sorted.len() - 1) as f64 * share) as usize]);
        let (floor, peak) = (at(0.1), at(0.95));
        let above_floor = ABOVE_FLOOR_DB.min((peak - floor) / 2.0);
        (peak - VOICE_RANGE_DB).max(floor + above_floor)
    }

    /// The stretches in which something sounds, in seconds, with the stops inside words. A click
    /// isn't one.
    pub(crate) fn voices(&self) -> &[(f64, f64)] {
        self.voices.get_or_init(|| self.find_voices())
    }

    fn find_voices(&self) -> Vec<(f64, f64)> {
        if self.db.is_empty() {
            return Vec::new();
        }
        let level = self.quiet_level();
        let windows = |seconds: f64| (seconds * self.rate).round() as usize;
        let mut voices: Vec<(usize, usize)> = Vec::new();
        let mut at = 0;
        for run in self
            .db
            .chunk_by(|a, b| (f64::from(*a) < level) == (f64::from(*b) < level))
        {
            let (from, to) = (at, at + run.len());
            at = to;
            if f64::from(run[0]) < level {
                continue;
            }
            match voices.last_mut() {
                Some(last) if from - last.1 < windows(STOP_SECONDS) => last.1 = to,
                _ => voices.push((from, to)),
            }
        }
        voices.retain(|(from, to)| to - from >= windows(CLICK_SECONDS));
        let seconds = |window: usize| window as f64 / self.rate;
        let voices = voices.into_iter();
        voices
            .map(|(from, to)| (seconds(from), seconds(to)))
            .collect()
    }

    /// The level at a moment of the file. None outside it.
    pub(super) fn level_at(&self, seconds: f64) -> Option<f64> {
        let window = (seconds * self.rate + 1e-9).floor();
        let db = (window >= 0.0).then(|| self.db.get(window as usize))??;
        Some(f64::from(*db))
    }
}

/// The level of byte 0 of a stored envelope, and how much each step of a byte adds.
const STORED_FLOOR_DB: f64 = -100.0;
const STORED_STEP_DB: f64 = 0.5;

/// What `atob` takes: padding may be missing.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

impl Envelope {
    /// As the analysis keeps it: one byte per window, in base64.
    pub fn to_stored(&self) -> Value {
        let byte = |db: &f32| {
            let steps = (f64::from(*db) - STORED_FLOOR_DB) / STORED_STEP_DB;
            if steps.is_finite() {
                round(steps).clamp(0.0, 255.0) as u8
            } else {
                0
            }
        };
        let bytes: Vec<u8> = self.db.iter().map(byte).collect();
        json!({
            "rate": number(self.rate),
            "db0": number(STORED_FLOOR_DB),
            "step": STORED_STEP_DB,
            "data": BASE64.encode(bytes),
        })
    }

    /// None for anything but a stored envelope.
    pub fn from_stored(stored: &Value) -> Option<Self> {
        let rate = stored["rate"].as_f64().filter(|rate| *rate > 0.0)?;
        let (floor, step) = (stored["db0"].as_f64()?, stored["step"].as_f64()?);
        let data = stored["data"].as_str()?;
        let data: Vec<u8> = data
            .bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        let level = |byte: u8| (floor + f64::from(byte) * step) as f32;
        let bytes = BASE64.decode(data).ok()?;
        Some(Self::new(rate, bytes.into_iter().map(level).collect()))
    }

    /// Whether it tells speech from quiet. A steady tone or a bed of music doesn't.
    pub fn tells_speech(&self) -> bool {
        let threshold = self.speech_threshold();
        let is_loud = |db: &f32| f64::from(*db) > threshold;
        self.db.iter().any(is_loud) && !self.db.iter().all(is_loud)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_envelope_reads_back_to_half_a_decibel() {
        let levels = vec![-100.0, -60.3, -12.5, 0.0, 40.0, f32::NEG_INFINITY];
        let stored = Envelope::new(100.0, levels).to_stored();
        let read = Envelope::from_stored(&stored).unwrap();
        assert_eq!(read.rate, 100.0);
        assert_eq!(read.db, [-100.0, -60.5, -12.5, 0.0, 27.5, -100.0]);
        assert!(Envelope::from_stored(&json!({ "rate": 100, "data": "AA" })).is_none());
    }
}
