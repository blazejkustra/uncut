//! A small Fourier transform for the camera's motion and the beats. The sizes are powers of two up
//! to 512.

use std::f64::consts::TAU;

/// Complex numbers in two lists.
#[derive(Clone, Default)]
pub(crate) struct Signal {
    pub re: Vec<f64>,
    pub im: Vec<f64>,
}

impl Signal {
    pub fn new(length: usize) -> Self {
        Self {
            re: vec![0.0; length],
            im: vec![0.0; length],
        }
    }
}

/// Which values of a signal a transform works on: `offset`, `offset + stride` and so on.
#[derive(Clone, Copy)]
pub(crate) struct Lane {
    pub offset: usize,
    pub stride: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Forward,
    /// Without the division by the length.
    Back,
}

/// A transform of one length, with its cosines and sines.
pub(crate) struct Transform {
    length: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
    swaps: Vec<(usize, usize)>,
}

impl Transform {
    pub fn new(length: usize) -> Self {
        let angle = |k: usize| TAU * k as f64 / length as f64;
        Self {
            length,
            cos: (0..length / 2).map(|k| angle(k).cos()).collect(),
            sin: (0..length / 2).map(|k| angle(k).sin()).collect(),
            swaps: swaps_of(length),
        }
    }

    /// Transforms `length` values in place.
    pub fn run(&self, signal: &mut Signal, lane: Lane, direction: Direction) {
        let place = |index: usize| lane.offset + index * lane.stride;
        let last = place(self.length - 1);
        let re = &mut signal.re[..=last];
        let im = &mut signal.im[..=last];
        for &(a, b) in &self.swaps {
            re.swap(place(a), place(b));
            im.swap(place(a), place(b));
        }
        let mut size = 2;
        while size <= self.length {
            let half = size / 2;
            let step = self.length / size;
            for start in (0..self.length).step_by(size) {
                for k in 0..half {
                    let cos = self.cos[k * step];
                    let sin = match direction {
                        Direction::Back => self.sin[k * step],
                        Direction::Forward => -self.sin[k * step],
                    };
                    let a = place(start + k);
                    let b = place(start + k + half);
                    let turned_re = re[b] * cos - im[b] * sin;
                    let turned_im = re[b] * sin + im[b] * cos;
                    re[b] = re[a] - turned_re;
                    im[b] = im[a] - turned_im;
                    re[a] += turned_re;
                    im[a] += turned_im;
                }
            }
            size *= 2;
        }
    }
}

/// The pairs that change places, so every value stands where its index with reversed bits is.
fn swaps_of(length: usize) -> Vec<(usize, usize)> {
    let bits = length.trailing_zeros();
    let reversed = |index: usize| index.reverse_bits() >> (usize::BITS - bits);
    (1..length)
        .map(|index| (index, reversed(index)))
        .filter(|(index, reversed)| index < reversed)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_is_one_line_and_comes_back() {
        let wave = |i: usize| (TAU * 3.0 * i as f64 / 16.0).cos();
        let mut signal = Signal::new(32);
        for i in 0..16 {
            signal.re[1 + i * 2] = wave(i);
        }
        let transform = Transform::new(16);
        let lane = Lane {
            offset: 1,
            stride: 2,
        };
        transform.run(&mut signal, lane, Direction::Forward);
        for i in 0..16 {
            let expected = if i == 3 || i == 13 { 8.0 } else { 0.0 };
            assert!((signal.re[1 + i * 2] - expected).abs() < 1e-9);
        }
        transform.run(&mut signal, lane, Direction::Back);
        for i in 0..16 {
            assert!((signal.re[1 + i * 2] / 16.0 - wave(i)).abs() < 1e-9);
            assert_eq!(signal.re[i * 2], 0.0);
        }
    }
}
