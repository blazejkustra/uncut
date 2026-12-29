//! How the picture moved since the frame before: phase correlation of their centres.

use std::f64::consts::TAU;

use crate::fft::{Direction, Lane, Signal, Transform};

pub(super) const WIDTH: usize = 128;
pub(super) const HEIGHT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Motion {
    /// Pixels. Positive when the picture moved to the right and down.
    pub x: f64,
    pub y: f64,
    /// How sure it is, from 0 to 1.
    pub likeness: f64,
}

/// A grey picture, a row after a row.
pub(super) struct Grey<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
    pub height: usize,
}

pub(super) struct Correlator {
    curve: Vec<f64>,
    along: Transform,
    down: Transform,
    last: Option<Signal>,
    spare: Signal,
}

impl Correlator {
    pub fn new() -> Self {
        let fade = |index: usize, length: usize| {
            0.5 - 0.5 * (TAU * (index as f64 + 0.5) / length as f64).cos()
        };
        let curve = (0..WIDTH * HEIGHT)
            .map(|index| fade(index % WIDTH, WIDTH) * fade(index / WIDTH, HEIGHT));
        Self {
            curve: curve.collect(),
            along: Transform::new(WIDTH),
            down: Transform::new(HEIGHT),
            last: None,
            spare: Signal::new(WIDTH * HEIGHT),
        }
    }

    /// How the picture moved since the last one that was given. Nothing for the first.
    pub fn add(&mut self, frame: &Grey) -> Option<Motion> {
        let mut spectrum = std::mem::take(&mut self.spare);
        self.load(frame, &mut spectrum);
        self.transform(&mut spectrum, Direction::Forward);
        let Some(mut product) = self.last.replace(spectrum) else {
            self.spare = Signal::new(WIDTH * HEIGHT);
            return None;
        };
        if let Some(spectrum) = &self.last {
            cross(spectrum, &mut product);
        }
        self.transform(&mut product, Direction::Back);
        let motion = motion_in(&product.re);
        self.spare = product;
        Some(motion)
    }

    fn load(&self, frame: &Grey, signal: &mut Signal) {
        let left = (frame.width - WIDTH) / 2;
        let top = (frame.height - HEIGHT) / 2;
        let rows = || {
            let rows = frame.pixels.chunks_exact(frame.width);
            rows.skip(top).take(HEIGHT)
        };
        let row_of = |row: &'_ [u8]| -> u64 {
            let pixels = row[left..left + WIDTH].iter();
            pixels.map(|pixel| u64::from(*pixel)).sum()
        };
        let sum: u64 = rows().map(row_of).sum();
        let mean = sum as f64 / (WIDTH * HEIGHT) as f64;
        let pixels = rows().flat_map(|row| &row[left..left + WIDTH]);
        for ((value, pixel), weight) in signal.re.iter_mut().zip(pixels).zip(&self.curve) {
            *value = (f64::from(*pixel) - mean) * weight;
        }
        signal.im.fill(0.0);
    }

    fn transform(&self, signal: &mut Signal, direction: Direction) {
        for row in 0..HEIGHT {
            let lane = Lane {
                offset: row * WIDTH,
                stride: 1,
            };
            self.along.run(signal, lane, direction);
        }
        for column in 0..WIDTH {
            let lane = Lane {
                offset: column,
                stride: WIDTH,
            };
            self.down.run(signal, lane, direction);
        }
    }
}

/// How the angles of two spectra differ. The result takes the place of the one before.
fn cross(now: &Signal, before: &mut Signal) {
    let now = now.re.iter().zip(&now.im);
    let before = before.re.iter_mut().zip(&mut before.im);
    for ((re, im), (before_re, before_im)) in now.zip(before) {
        let product_re = re * *before_re + im * *before_im;
        let product_im = im * *before_re - re * *before_im;
        let size = product_re.hypot(product_im);
        let is_heard = size > 1e-9;
        *before_re = if is_heard { product_re / size } else { 0.0 };
        *before_im = if is_heard { product_im / size } else { 0.0 };
    }
}

fn motion_in(likeness: &[f64]) -> Motion {
    let mut best = 0;
    for (index, value) in likeness.iter().enumerate() {
        if *value > likeness[best] {
            best = index;
        }
    }
    let (x, y) = (best % WIDTH, best / WIDTH);
    let at =
        |x: usize, y: usize| likeness[y % HEIGHT * WIDTH + x % WIDTH] / (WIDTH * HEIGHT) as f64;
    let peak = at(x, y);
    let shift_x = part_of_pixel(at(x + WIDTH - 1, y), peak, at(x + 1, y));
    let shift_y = part_of_pixel(at(x, y + HEIGHT - 1), peak, at(x, y + 1));
    Motion {
        x: around_zero(x as f64 + shift_x, WIDTH as f64),
        y: around_zero(y as f64 + shift_y, HEIGHT as f64),
        likeness: peak,
    }
}

/// The part of a pixel, from how much of the peak is in the larger neighbour (Foroosh 2002).
fn part_of_pixel(before: f64, peak: f64, after: f64) -> f64 {
    let (neighbour, side) = if after >= before {
        (after, 1.0)
    } else {
        (before, -1.0)
    };
    if neighbour <= 0.0 || peak <= 0.0 {
        return 0.0;
    }
    side * (neighbour / (neighbour + peak)).min(0.5)
}

fn around_zero(shift: f64, length: f64) -> f64 {
    if shift > length / 2.0 {
        shift - length
    } else {
        shift
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(shift_x: usize, shift_y: usize) -> Vec<u8> {
        let spot = |x: usize, y: usize| {
            let seed = (x / 3 * 7919 + y / 3 * 104_729) % 251;
            seed as u8
        };
        (0..72)
            .flat_map(|y| (0..128).map(move |x| spot(x + 40 - shift_x, y + 40 - shift_y)))
            .collect()
    }

    #[test]
    fn a_moved_picture_tells_how_far() {
        let mut correlator = Correlator::new();
        let mut add = |shift_x, shift_y| {
            correlator.add(&Grey {
                pixels: &picture(shift_x, shift_y),
                width: 128,
                height: 72,
            })
        };
        assert_eq!(add(10, 10), None);
        let motion = add(15, 8).unwrap();
        assert!((motion.x - 5.0).abs() < 0.5, "{motion:?}");
        assert!((motion.y + 2.0).abs() < 0.5, "{motion:?}");
        assert!(motion.likeness > 0.3, "{motion:?}");
        let still = add(15, 8).unwrap();
        assert!(still.x.abs() < 0.01 && still.likeness > 0.95, "{still:?}");
    }
}
