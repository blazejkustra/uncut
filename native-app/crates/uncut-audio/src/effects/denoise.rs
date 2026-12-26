use std::fmt;
use std::sync::{Arc, LazyLock};

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use uncut_core::sound::Denoise as Settings;

/// Samples from one frame to the next, 12.5 ms.
pub const HOP: usize = 600;
const FRAME: usize = 3 * HOP;
/// A frame is followed by silence up to here, a length that transforms fast.
const LENGTH: usize = 2048;
const BINS: usize = LENGTH / 2 + 1;
/// Noise swings around its level: taken for a bit less than twice as strong, its peaks go too.
const NOISE_WITH_PEAKS: f32 = 1.95;
/// How much of what a frame lets through is taken over from the one before it. More of it makes
/// what is left of the noise steadier and speech duller.
const MEMORY: f32 = 0.5;
/// Noise this much weaker than the signal around it is covered by it, and left alone: 14 dB.
const COVERED: f32 = 0.04;
/// A signal covers what lies up to this many bins away.
const COVER_REACH: usize = 2;
/// How much of a cover grows in one hop.
const COVER_GROWTH: f32 = 0.4;
/// How much of a cover is left a hop later: it goes down by 1 dB, 82 dB a second.
const COVER_LEFT: f32 = 0.79;

/// Takes steady noise out. Each frequency is turned down by as much as it consists of noise, after
/// Ephraim and Malah (1984): a frequency's share of signal is estimated from this frame and from
/// what the last one let through. Noise that a louder sound covers stays.
///
/// The numbers above are fitted to what ffmpeg's afftdn, which the app exported with so far, does
/// to white noise, steps of it, tones and voices.
#[derive(Clone)]
pub struct Denoiser {
    transform: Transform,
    /// The power of the noise in a bin.
    noise: f32,
    least_gain: f32,
    /// By bin, its gain in the frame at hand, before the least one.
    gains: Vec<f32>,
    /// What came in and isn't a whole hop yet.
    waiting: Vec<[f32; 2]>,
    sides: [Side; 2],
}

#[derive(Clone)]
struct Transform {
    forward: Arc<dyn RealToComplex<f32>>,
    backward: Arc<dyn ComplexToReal<f32>>,
    window: Arc<[f32]>,
    frame: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
}

#[derive(Clone)]
struct Side {
    /// The last frame's worth of samples.
    heard: Vec<f32>,
    /// The sum of the frames so far, from the first sample that isn't given out.
    sum: Vec<f32>,
    /// By bin, how much signal the last frame let through, in units of the noise.
    signal: Vec<f32>,
    /// By bin, how much signal there is around it or was a moment ago, in the same units.
    cover: Vec<f32>,
}

impl fmt::Debug for Denoiser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Denoiser")
            .field("noise", &self.noise)
            .field("least_gain", &self.least_gain)
            .finish_non_exhaustive()
    }
}

struct Plans {
    forward: Arc<dyn RealToComplex<f32>>,
    backward: Arc<dyn ComplexToReal<f32>>,
    window: Arc<[f32]>,
}

static PLANS: LazyLock<Plans> = LazyLock::new(|| {
    let mut planner = RealFftPlanner::new();
    let turn = |k: usize| std::f32::consts::TAU * k as f32 / FRAME as f32;
    let window = (0..FRAME).map(|k| 0.5 - 0.5 * turn(k).cos());
    Plans {
        forward: planner.plan_fft_forward(LENGTH),
        backward: planner.plan_fft_inverse(LENGTH),
        window: window.collect(),
    }
});

impl Transform {
    fn new() -> Self {
        let forward = Arc::clone(&PLANS.forward);
        let backward = Arc::clone(&PLANS.backward);
        let room = forward.get_scratch_len().max(backward.get_scratch_len());
        Self {
            window: Arc::clone(&PLANS.window),
            frame: forward.make_input_vec(),
            spectrum: forward.make_output_vec(),
            scratch: vec![Complex::default(); room],
            forward,
            backward,
        }
    }

    fn analyse(&mut self, sound: &[f32]) {
        for ((into, sample), weight) in self.frame.iter_mut().zip(sound).zip(&*self.window) {
            *into = sample * weight;
        }
        self.frame[FRAME..].fill(0.0);
        self.forward
            .process_with_scratch(&mut self.frame, &mut self.spectrum, &mut self.scratch)
            .expect("buffers of the plan's lengths");
    }

    /// Adds what is left of the spectrum, faded once more so that no edge of a frame is heard.
    /// Three squares of Hann windows at a time add up to 1.125.
    fn add_to(&mut self, sum: &mut [f32]) {
        const SCALE: f32 = 1.0 / (1.125 * LENGTH as f32);
        self.spectrum[0].im = 0.0;
        self.spectrum[BINS - 1].im = 0.0;
        self.backward
            .process_with_scratch(&mut self.spectrum, &mut self.frame, &mut self.scratch)
            .expect("buffers of the plan's lengths");
        for ((sum, sample), weight) in sum.iter_mut().zip(&self.frame).zip(&*self.window) {
            *sum += sample * weight * SCALE;
        }
    }
}

impl Denoiser {
    pub fn new(settings: &Settings) -> Self {
        let side = Side {
            heard: vec![0.0; FRAME],
            sum: vec![0.0; FRAME],
            signal: vec![0.0; BINS],
            cover: vec![0.0; BINS],
        };
        let mut denoiser = Self {
            transform: Transform::new(),
            noise: 0.0,
            least_gain: 1.0,
            gains: vec![0.0; BINS],
            waiting: Vec::with_capacity(HOP),
            sides: [side.clone(), side],
        };
        denoiser.set(settings);
        denoiser
    }

    pub fn set(&mut self, settings: &Settings) {
        let power: f32 = self.transform.window.iter().map(|it| it * it).sum();
        self.noise = 10_f64.powf(settings.floor_db / 10.0) as f32 * power * NOISE_WITH_PEAKS;
        self.least_gain = 10_f64.powf(-settings.reduction_db() / 20.0) as f32;
    }

    /// Gives as many whole hops as it can. The first two are what lies before the sound, so what
    /// comes out is always `DELAY` samples late.
    pub fn process(&mut self, sound: &mut Vec<[f32; 2]>) {
        self.waiting.append(sound);
        let whole = self.waiting.len() / HOP * HOP;
        for hop in 0..whole / HOP {
            let from = sound.len();
            sound.resize(from + HOP, [0.0; 2]);
            for side in 0..2 {
                let heard = self.waiting[hop * HOP..][..HOP].iter();
                self.sides[side].take_in(heard.map(|sample| sample[side]));
                self.clean(side);
                let given = self.sides[side].give_out();
                for (out, sample) in sound[from..].iter_mut().zip(given) {
                    out[side] = sample;
                }
            }
        }
        self.waiting.drain(..whole);
    }

    pub const DELAY: usize = FRAME - HOP;

    fn clean(&mut self, side: usize) {
        let Side {
            heard,
            sum,
            signal,
            cover,
        } = &mut self.sides[side];
        self.transform.analyse(heard);
        for ((bin, signal), kept) in self
            .transform
            .spectrum
            .iter()
            .zip(signal.iter_mut())
            .zip(&mut self.gains)
        {
            let level = bin.norm_sqr() / self.noise;
            let share = MEMORY * *signal + (1.0 - MEMORY) * (level - 1.0).max(0.0);
            let gain = share / (1.0 + share);
            *signal = gain * gain * level;
            *kept = gain;
        }
        renew(cover, signal);
        let least_power = self.least_gain * self.least_gain;
        for ((bin, gain), cover) in self
            .transform
            .spectrum
            .iter_mut()
            .zip(&self.gains)
            .zip(cover)
        {
            *bin *= at_least(*gain, (COVERED * *cover).clamp(least_power, 1.0));
        }
        self.transform.add_to(sum);
    }
}

/// A gain that goes over to the least one smoothly, given the power of that.
fn at_least(gain: f32, least_power: f32) -> f32 {
    let bent = gain * gain.sqrt();
    let bent_least = least_power.sqrt() * least_power.sqrt().sqrt();
    let sum = bent + bent_least * (1.0 - bent);
    (sum * sum).cbrt()
}

/// What the signal of this frame covers, and what is left of the last frames' cover.
fn renew(cover: &mut [f32], signal: &[f32]) {
    for (bin, cover) in cover.iter_mut().enumerate() {
        let first = bin.saturating_sub(COVER_REACH);
        let end = (bin + COVER_REACH + 1).min(signal.len());
        let around = signal[first..end].iter().sum::<f32>() / (end - first) as f32;
        let grown = *cover + COVER_GROWTH * (around - *cover);
        *cover = grown.max(*cover * COVER_LEFT);
    }
}

impl Side {
    fn take_in(&mut self, hop: impl Iterator<Item = f32>) {
        self.heard.copy_within(HOP.., 0);
        for (place, sample) in self.heard[FRAME - HOP..].iter_mut().zip(hop) {
            *place = sample;
        }
    }

    /// The first hop of the sum, to which no later frame adds.
    fn give_out(&mut self) -> [f32; HOP] {
        let mut hop = [0.0; HOP];
        hop.copy_from_slice(&self.sum[..HOP]);
        self.sum.copy_within(HOP.., 0);
        self.sum[FRAME - HOP..].fill(0.0);
        hop
    }
}
