use ebur128::{EbuR128, Mode};
use uncut_media::Cancel;

use super::LoudnessError;
use super::meter::{add_to, meter, tenths};
use crate::{BLOCK, MixEngine, RATE};

/// The readings are this far apart, in blocks.
const READ_EVERY: usize = 10;
/// The floor of a reading, in LUFS.
const FLOOR: f64 = -120.0;
/// Readings until 400 ms and 3 s have been heard. Shorter ones say nothing.
const MOMENTARY: usize = 4;
const SHORT_TERM: usize = 30;
/// A whole mix that is quieter counts as silent.
const SILENT: f64 = -70.0;

/// The loudness of a mix over time, before its loudness gain and limiter. In LUFS.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoudnessTrace {
    /// Of all of it. None for silence.
    pub lufs: Option<f64>,
    pub true_peak_db: Option<f64>,
    /// Of the 400 ms that end with each tenth of a second.
    pub momentary: Vec<f64>,
    /// Of the 3 s that do.
    pub short_term: Vec<f64>,
}

impl LoudnessTrace {
    /// Seconds between two readings.
    pub const STEP: f64 = (READ_EVERY * BLOCK) as f64 / RATE as f64;

    /// Of the first `length` samples of a mix. Stops early when it is cancelled.
    pub fn of(mix: &mut MixEngine, length: u64, cancel: &Cancel) -> Result<Self, LoudnessError> {
        let mut trace = Self::default();
        let mut meter = meter(Mode::I | Mode::TRUE_PEAK | Mode::M | Mode::S);
        let mut block = [[0.0; 2]; BLOCK];
        let mut blocks = 0_usize;
        mix.seek(0);
        while mix.position() < length && !cancel.is_cancelled() {
            let left = (length - mix.position()).min(BLOCK as u64) as usize;
            mix.read(&mut block);
            add_to(&mut meter, &block[..left]);
            blocks += 1;
            if blocks.is_multiple_of(READ_EVERY) {
                trace.read(&meter);
            }
        }
        if let Some((media, error)) = mix.take_errors().into_iter().next() {
            return Err(LoudnessError::Media(media, error));
        }
        trace.finish(&meter);
        Ok(trace)
    }

    fn read(&mut self, meter: &EbuR128) {
        let reading =
            |lufs: Result<f64, _>| lufs.map_or(FLOOR, |lufs: f64| tenths(lufs.max(FLOOR)));
        let heard = self.momentary.len() + 1;
        let full = |window, lufs| if heard < window { FLOOR } else { lufs };
        let momentary = reading(meter.loudness_momentary());
        self.momentary.push(full(MOMENTARY, momentary));
        let short_term = reading(meter.loudness_shortterm());
        self.short_term.push(full(SHORT_TERM, short_term));
    }

    fn finish(&mut self, meter: &EbuR128) {
        let lufs = meter.loudness_global().ok().filter(|lufs| *lufs > SILENT);
        let peak = |side| meter.true_peak(side).unwrap_or(0.0);
        let peak = 20.0 * peak(0).max(peak(1)).log10();
        self.lufs = lufs.map(tenths);
        self.true_peak_db = lufs.and(Some(tenths(peak)));
    }
}
