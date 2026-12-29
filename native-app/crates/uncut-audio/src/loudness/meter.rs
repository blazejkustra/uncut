use ebur128::{EbuR128, Mode};

use crate::{BLOCK, Block, RATE};

/// Quieter than this is silence, in LUFS.
const SILENCE: f64 = -70.0;
/// The momentary loudness is read this often, in blocks.
const MOMENTARY_EVERY: usize = 10;

/// How loud a whole mix is, after EBU R 128.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    pub lufs: f64,
    /// Between the samples too.
    pub true_peak_db: f64,
}

pub struct LoudnessMeter(EbuR128);

impl Default for LoudnessMeter {
    fn default() -> Self {
        Self(meter(Mode::I | Mode::TRUE_PEAK))
    }
}

impl LoudnessMeter {
    pub fn add(&mut self, sound: &[[f32; 2]]) {
        add_to(&mut self.0, sound);
    }

    /// None for silence. Rounded to 0.1, as loudness is told.
    pub fn loudness(&self) -> Option<Loudness> {
        let lufs = tenths(self.0.loudness_global().ok()?);
        let peak = |side| self.0.true_peak(side).unwrap_or(0.0);
        (lufs > SILENCE).then(|| Loudness {
            lufs,
            true_peak_db: tenths(20.0 * peak(0).max(peak(1)).log10()),
        })
    }
}

/// How loud the last 400 ms are.
pub struct MomentaryMeter {
    meter: EbuR128,
    blocks: usize,
    lufs: Option<f32>,
}

impl Default for MomentaryMeter {
    fn default() -> Self {
        Self {
            meter: meter(Mode::M),
            blocks: 0,
            lufs: None,
        }
    }
}

impl MomentaryMeter {
    pub fn add(&mut self, block: &Block) -> Option<f32> {
        add_to(&mut self.meter, block);
        self.blocks += 1;
        if self.blocks.is_multiple_of(MOMENTARY_EVERY) {
            let lufs = self.meter.loudness_momentary().ok();
            let heard = lufs.filter(|lufs| *lufs > SILENCE);
            self.lufs = heard.map(|lufs| lufs as f32);
        }
        self.lufs
    }

    pub fn reset(&mut self) {
        self.meter.reset();
        self.blocks = 0;
        self.lufs = None;
    }
}

pub(super) fn meter(mode: Mode) -> EbuR128 {
    EbuR128::new(2, RATE, mode).expect("a stereo meter at 48 kHz")
}

pub(super) fn add_to(meter: &mut EbuR128, sound: &[[f32; 2]]) {
    for block in sound.chunks(BLOCK) {
        let added = meter.add_frames_f32(block.as_flattened());
        added.expect("whole samples for both sides");
    }
}

pub(super) fn tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}
