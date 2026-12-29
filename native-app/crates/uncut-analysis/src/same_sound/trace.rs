use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use uncut_media::{Cancel, MediaError, SoundSource};

/// Moments a second.
pub(super) const RATE: f64 = 100.0;
pub(super) const BANDS: usize = 12;
/// In Hz. Speech has most of what tells one moment from another in here.
const LOWEST: f64 = 150.0;
const HIGHEST: f64 = 7000.0;
/// What is listened to at once, in seconds.
const WINDOW: f64 = 0.032;
/// A rise is measured from this many moments before to as many after.
const REACH: usize = 2;
/// Of a hundredth of the full power, so that the noise of 16 bits counts as silence.
const FLOOR: f32 = 1e-9;
/// Louder steps than this count as this one: a door that slams is one moment among many.
const LARGEST_STEP_DB: f32 = 12.0;
const CHUNK: usize = 32 * 1024;

pub(super) type Moment = [i8; BANDS];

/// What a sound is recognised by: how fast it gets louder or quieter in each band, in 4 MB an hour.
/// Neither its level nor a steady noise in it matters.
#[derive(Clone, Debug, Default)]
pub struct SoundTrace {
    pub(super) moments: Vec<Moment>,
}

impl SoundTrace {
    /// Hears a sound to its end. `on_progress` hears how much is done, from 0 to 1.
    pub fn of(
        sound: &mut dyn SoundSource,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Self, MediaError> {
        let info = sound.info();
        let channels = usize::from(info.channels.max(1));
        let mut listener = Listener::new(info.rate);
        let mut samples = vec![0.0; CHUNK * channels];
        let mut at = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(MediaError::Cancelled);
            }
            let count = match sound.read(at, &mut samples) {
                Ok(count) => count,
                Err(error) if at < u64::from(info.rate) => return Err(error),
                Err(_) => 0,
            };
            if count == 0 {
                return Ok(listener.finish());
            }
            let heard = samples[..count * channels].chunks_exact(channels);
            listener.hear(heard.map(|sample| sample.iter().sum::<f32>() / channels as f32));
            at += count as u64;
            on_progress((at as f64 / info.samples.max(1) as f64).min(1.0));
        }
    }

    pub fn seconds(&self) -> f64 {
        self.moments.len() as f64 / RATE
    }
}

struct Listener {
    rate: f64,
    transform: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// The lines of the spectrum in each band.
    bands: [(usize, usize); BANDS],
    /// From `first` on, counted in samples of the file.
    samples: VecDeque<f32>,
    first: i64,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    heard: usize,
    levels: VecDeque<[f32; BANDS]>,
    moments: Vec<Moment>,
}

impl Listener {
    fn new(rate: u32) -> Self {
        let rate = f64::from(rate);
        let length = ((WINDOW * rate) as usize).max(16);
        let size = length.next_power_of_two();
        let transform = RealFftPlanner::new().plan_fft_forward(size);
        let window = (0..length).map(|at| {
            let turn = TAU * (at as f32 + 0.5) / length as f32;
            (1.0 - turn.cos()) / length as f32
        });
        let before = (length / 2) as i64;
        Self {
            rate,
            window: window.collect(),
            bands: std::array::from_fn(|band| lines_of(band, size, rate)),
            samples: std::iter::repeat_n(0.0, length / 2).collect(),
            first: -before,
            input: transform.make_input_vec(),
            spectrum: transform.make_output_vec(),
            scratch: transform.make_scratch_vec(),
            transform,
            heard: 0,
            levels: VecDeque::new(),
            moments: vec![[0; BANDS]; REACH],
        }
    }

    fn hear(&mut self, samples: impl Iterator<Item = f32>) {
        self.samples.extend(samples);
        while self.measure_next() {}
    }

    /// Measures the next moment, when all of its sound is there.
    fn measure_next(&mut self) -> bool {
        let middle = (self.heard as f64 * self.rate / RATE).round() as i64;
        let from = middle - (self.window.len() / 2) as i64;
        let gone = usize::try_from(from - self.first).unwrap_or(0);
        if self.samples.len() < gone + self.window.len() {
            return false;
        }
        self.samples.drain(..gone);
        self.first += gone as i64;
        self.input.fill(0.0);
        let heard = self.samples.iter().zip(&self.window);
        for (into, (sample, weight)) in self.input.iter_mut().zip(heard) {
            *into = sample * weight;
        }
        let transformed = self.transform.process_with_scratch(
            &mut self.input,
            &mut self.spectrum,
            &mut self.scratch,
        );
        transformed.expect("the buffers have the lengths the transform asked for");
        self.levels.push_back(self.bands.map(|(from, to)| {
            let power: f32 = self.spectrum[from..to].iter().map(Complex::norm_sqr).sum();
            10.0 * (power + FLOOR).log10()
        }));
        self.heard += 1;
        if self.levels.len() > 2 * REACH {
            self.moments
                .push(rise(&self.levels[0], &self.levels[2 * REACH]));
            self.levels.pop_front();
        }
        true
    }

    fn finish(mut self) -> SoundTrace {
        self.hear(std::iter::repeat_n(0.0, self.window.len() / 2));
        SoundTrace {
            moments: self.moments,
        }
    }
}

fn rise(before: &[f32; BANDS], after: &[f32; BANDS]) -> Moment {
    std::array::from_fn(|band| {
        let step = (after[band] - before[band]) / LARGEST_STEP_DB;
        (step.clamp(-1.0, 1.0) * f32::from(i8::MAX)) as i8
    })
}

/// None of the lines above what the rate can hold.
fn lines_of(band: usize, size: usize, rate: f64) -> (usize, usize) {
    let line = |edge: usize| {
        let hertz = LOWEST * (HIGHEST / LOWEST).powf(edge as f64 / BANDS as f64);
        ((hertz / rate * size as f64).round() as usize).min(size / 2)
    };
    let from = line(band);
    (from, line(band + 1).max(from + 1).min(size / 2).max(from))
}
