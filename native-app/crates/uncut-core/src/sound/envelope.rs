use std::sync::OnceLock;

/// Speech lies within this many dB of the loud parts of a recording.
const SPEECH_RANGE_DB: f64 = 25.0;
/// And at least this far over its quiet parts.
const ABOVE_FLOOR_DB: f64 = 10.0;

/// The loudness of a file over time, from the analysis.
#[derive(Clone, Debug)]
pub struct Envelope {
    /// Windows per second.
    pub rate: f64,
    /// The level of each window in dBFS. Empty for a file without sound.
    pub db: Vec<f32>,
    speech_threshold: OnceLock<f64>,
}

impl Envelope {
    pub fn new(rate: f64, db: Vec<f32>) -> Self {
        Self {
            rate,
            db,
            speech_threshold: OnceLock::new(),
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

    /// The level at a moment of the file. None outside it.
    pub(super) fn level_at(&self, seconds: f64) -> Option<f64> {
        let window = (seconds * self.rate + 1e-9).floor();
        let db = (window >= 0.0).then(|| self.db.get(window as usize))??;
        Some(f64::from(*db))
    }
}
