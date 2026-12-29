//! A sound at another rate, as the codec was trained with: a sinc under a Hann window.

use std::f64::consts::PI;

const CROSSINGS: f64 = 6.0;
const ROLLOFF: f64 = 0.99;

fn common_divisor(a: usize, b: usize) -> usize {
    if b == 0 { a } else { common_divisor(b, a % b) }
}

pub(crate) fn resample(sound: &[f32], from: u32, to: u32) -> Vec<f32> {
    let (from, to) = (from as usize, to as usize);
    if from == to {
        return sound.to_vec();
    }
    let common = common_divisor(from, to);
    let (from, to) = (from / common, to / common);
    let base = from.min(to) as f64 * ROLLOFF;
    let width = (CROSSINGS * from as f64 / base).ceil() as usize;
    let taps = 2 * width + from;
    let tap = |phase: usize, tap: usize| {
        let at = (tap as f64 - width as f64) / from as f64 - phase as f64 / to as f64;
        let t = (at * base).clamp(-CROSSINGS, CROSSINGS);
        let window = (t * PI / CROSSINGS / 2.0).cos().powi(2);
        let x = t * PI;
        let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
        sinc * window * base / from as f64
    };
    let phases: Vec<Vec<f64>> = (0..to)
        .map(|phase| (0..taps).map(|at| tap(phase, at)).collect())
        .collect();
    let sample = |at: usize| {
        let start = at / to * from;
        let near = phases[at % to].iter().enumerate();
        let sum: f64 = near
            .filter_map(|(tap, share)| {
                let value = sound.get((start + tap).checked_sub(width)?)?;
                Some(f64::from(*value) * share)
            })
            .sum();
        sum as f32
    };
    (0..(to * sound.len()).div_ceil(from)).map(sample).collect()
}
