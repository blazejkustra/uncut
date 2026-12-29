//! How much a sound rises from one moment to the next: the change of its spectrum in bands spaced
//! as the ear hears them. Only a few numbers a frame are kept, so an hour of sound costs a few MB.

use std::f64::consts::TAU;

use super::params::{
    BAND_HIGH, BAND_LOW, BANDS, HOP, LEAST_FLOOR, LOW_HZ, PEAK_DECAY, RANGE_DB, SAMPLE_RATE, WINDOW,
};
use crate::fft::{Direction, Lane, Signal, Transform};
use crate::loudness::each_sample;

const WHOLE: Lane = Lane {
    offset: 0,
    stride: 1,
};

pub(super) struct Rises {
    /// One value a frame. Frame `k` is around sample `k * HOP`.
    pub all: Vec<f32>,
    /// The power of the low bands in each frame.
    pub low_power: Vec<f32>,
    /// How long the sound is.
    pub seconds: f64,
}

/// Which band each value of the spectrum is in.
struct Bands {
    of_bin: Vec<Option<usize>>,
    count: usize,
    /// The bands below this one are kicks and bass.
    low: usize,
}

impl Bands {
    fn new() -> Self {
        let mel = |hz: f64| 2595.0 * (1.0 + hz / 700.0).log10();
        let (low, high) = (mel(BAND_LOW), mel(BAND_HIGH));
        let mut bands = Self {
            of_bin: Vec::with_capacity(WINDOW / 2 + 1),
            count: 0,
            low: 0,
        };
        let mut last = None;
        for bin in 0..=WINDOW / 2 {
            let hz = (bin * SAMPLE_RATE) as f64 / WINDOW as f64;
            if !(BAND_LOW..=BAND_HIGH).contains(&hz) {
                bands.of_bin.push(None);
                continue;
            }
            let band = ((mel(hz) - low) / (high - low) * BANDS).floor();
            let band = Some(band.min(BANDS - 1.0) as usize);
            if band != last {
                last = band;
                bands.count += 1;
            }
            bands.of_bin.push(Some(bands.count - 1));
            if hz < LOW_HZ {
                bands.low = bands.count;
            }
        }
        bands
    }
}

/// Listens to a sound that comes in pieces.
pub(super) struct Listener {
    recent: Vec<f64>,
    written: usize,
    curve: Vec<f64>,
    signal: Signal,
    transform: Transform,
    bands: Bands,
    before: Vec<f64>,
    now: Vec<f64>,
    peak: f64,
    all: Vec<f32>,
    low: Vec<f32>,
    low_power: Vec<f32>,
    odd: Option<u8>,
    samples: usize,
}

impl Listener {
    pub fn new() -> Self {
        let bands = Bands::new();
        let angle = |i: usize| TAU * i as f64 / WINDOW as f64;
        Self {
            recent: vec![0.0; WINDOW],
            written: WINDOW / 2,
            curve: (0..WINDOW).map(|i| 0.5 - 0.5 * angle(i).cos()).collect(),
            signal: Signal::new(WINDOW),
            transform: Transform::new(WINDOW),
            before: vec![0.0; bands.count],
            now: vec![0.0; bands.count],
            bands,
            peak: 0.0,
            all: Vec::new(),
            low: Vec::new(),
            low_power: Vec::new(),
            odd: None,
            samples: 0,
        }
    }

    pub fn add(&mut self, bytes: &[u8]) {
        let mut odd = self.odd.take();
        each_sample(bytes, &mut odd, |sample| {
            self.samples += 1;
            self.add_sample(f64::from(sample) / 32768.0);
        });
        self.odd = odd;
    }

    fn add_sample(&mut self, sample: f64) {
        self.recent[self.written % WINDOW] = sample;
        self.written += 1;
        if self.written >= WINDOW && (self.written - WINDOW).is_multiple_of(HOP) {
            self.end_frame();
        }
    }

    /// The loudness of each band and the power of the low ones.
    fn hear(&mut self) -> f64 {
        let oldest = self.written % WINDOW;
        let (late, early) = self.recent.split_at(oldest);
        let samples = early.iter().chain(late).zip(&self.curve);
        for (value, (sample, weight)) in self.signal.re.iter_mut().zip(samples) {
            *value = sample * weight;
        }
        self.signal.im.fill(0.0);
        self.transform
            .run(&mut self.signal, WHOLE, Direction::Forward);
        self.now.fill(0.0);
        let mut power = 0.0;
        for (bin, band) in self.bands.of_bin.iter().enumerate() {
            let Some(band) = *band else { continue };
            let size = self.signal.re[bin].hypot(self.signal.im[bin]);
            self.now[band] += size;
            if band < self.bands.low {
                power += size * size;
            }
        }
        power
    }

    fn end_frame(&mut self) {
        let power = self.hear();
        let top = self.now.iter().copied().fold(0.0, f64::max);
        self.peak = top.max(self.peak * PEAK_DECAY);
        let floor = LEAST_FLOOR.max(self.peak * 10_f64.powf(-RANGE_DB / 20.0));
        let mut all = 0.0;
        let mut low = 0.0;
        for (band, (now, before)) in self.now.iter_mut().zip(&self.before).enumerate() {
            *now = (now.max(floor) / floor).ln();
            let rise = (*now - before).max(0.0);
            all += rise;
            if band < self.bands.low {
                low += rise;
            }
        }
        let is_first = self.all.is_empty();
        self.all.push(if is_first { 0.0 } else { all as f32 });
        self.low.push(if is_first { 0.0 } else { low as f32 });
        self.low_power.push(power as f32);
        std::mem::swap(&mut self.now, &mut self.before);
    }

    pub fn finish(mut self) -> Rises {
        for _ in 0..WINDOW / 2 {
            self.add_sample(0.0);
        }
        let (all, low) = (deviation(&self.all), deviation(&self.low));
        let in_deviations = |value: f32, deviation: f64| {
            if deviation == 0.0 {
                0.0
            } else {
                f64::from(value) / deviation
            }
        };
        for (value, low_value) in self.all.iter_mut().zip(&self.low) {
            *value = (in_deviations(*value, all) + in_deviations(*low_value, low)) as f32;
        }
        Rises {
            all: self.all,
            low_power: self.low_power,
            seconds: self.samples as f64 / SAMPLE_RATE as f64,
        }
    }
}

fn deviation(values: &[f32]) -> f64 {
    let count = values.len().max(1) as f64;
    let mean = values.iter().map(|value| f64::from(*value)).sum::<f64>() / count;
    let squares = values
        .iter()
        .map(|value| (f64::from(*value) - mean).powi(2));
    (squares.sum::<f64>() / count).sqrt()
}
