//! Confetti and dots, many small pieces that are drawn at once.

use std::f64::consts::TAU;

use kurbo::Affine;

use crate::draw::Piece;
use crate::node::{Color, Confetti, Particles};
use crate::resolve::turn;

/// In heights of the box per second and second.
const GRAVITY: f64 = 0.9;
const DRAG: f64 = 1.2;
/// The longest a piece is in the air, in seconds.
const LIFE: f64 = 3.5;
/// The share of its time after which a piece starts to fade.
const FADES_AT: f64 = 0.7;
const DARKEST: f64 = 0.72;
const PAPER_HEIGHT: f64 = 0.6;

pub(crate) fn particles(node: &Particles) -> Vec<Piece> {
    let colors = node.colors.iter().cycle();
    let points = node.points.iter().zip(colors);
    let dot = |([x, y], color): (&[f64; 2], &Color)| Piece {
        place: Affine::translate((*x, *y)) * Affine::scale(node.size),
        color: *color,
        is_round: true,
    };
    points.map(dot).collect()
}

/// The numbers a piece of confetti is thrown with.
struct Throw {
    angle: f64,
    velocity: f64,
    color: Color,
    is_round: bool,
    size: f64,
    /// Turns and flips, in radians per second.
    spin: f64,
    flip: f64,
    phase: f64,
    sway: f64,
    sway_rate: f64,
    lasts: f64,
}

impl Throw {
    fn new(node: &Confetti, height: f64, random: &mut Random) -> Self {
        let mut next = || random.next();
        Self {
            angle: node.angle.to_radians() + (next() - 0.5) * node.spread.to_radians(),
            velocity: node.velocity * height * (0.45 + 0.55 * next()),
            color: node.colors[(next() * node.colors.len() as f64) as usize],
            is_round: next() * 3.0 >= 2.0,
            size: node.size * height * 0.01 * (0.6 + 0.8 * next()),
            spin: (next() - 0.5) * 12.0,
            flip: 4.0 + next() * 8.0,
            phase: next() * TAU,
            sway: (0.004 + next() * 0.012) * height,
            sway_rate: 2.0 + next() * 3.0,
            lasts: LIFE * (0.75 + 0.25 * next()),
        }
    }

    /// How far it got, slowed down by the air.
    fn travel(seconds: f64, velocity: f64, gravity: f64) -> f64 {
        let slowed = 1.0 - libm::exp(-DRAG * seconds);
        (gravity * seconds + (velocity - gravity / DRAG) * slowed) / DRAG
    }

    fn piece(&self, node: &Confetti, [width, height]: [f64; 2]) -> Option<Piece> {
        let seconds = node.seconds;
        if seconds >= self.lasts {
            return None;
        }
        let (sin, cos) = libm::sincos(self.angle);
        let swing = libm::sin(self.sway_rate * seconds + self.phase);
        let x = node.origin[0] * width
            + Self::travel(seconds, cos * self.velocity, 0.0)
            + self.sway * swing * (1.0 - libm::exp(-2.0 * seconds));
        let y =
            node.origin[1] * height + Self::travel(seconds, -sin * self.velocity, GRAVITY * height);
        let room = 2.0 * self.size;
        if x < -room || x > width + room || y > height + room {
            return None;
        }
        let tilt = libm::cos(self.flip * seconds + self.phase);
        let shade = (DARKEST + (1.0 - DARKEST) * tilt.abs()) as f32;
        let fades_at = self.lasts * FADES_AT;
        let left = 1.0 - ((seconds - fades_at) / (self.lasts - fades_at)).max(0.0);
        let [r, g, b, a] = self.color.0;
        let flat = if self.is_round { 1.0 } else { PAPER_HEIGHT };
        Some(Piece {
            place: Affine::translate((x, y))
                * turn((self.phase + self.spin * seconds).to_degrees())
                * Affine::scale_non_uniform(self.size, self.size * flat * tilt),
            color: Color([r * shade, g * shade, b * shade, a]).with_opacity(left),
            is_round: self.is_round,
        })
    }
}

pub(crate) fn confetti(node: &Confetti, size: [f64; 2]) -> Vec<Piece> {
    if node.seconds < 0.0 || node.colors.is_empty() {
        return Vec::new();
    }
    let mut random = Random(node.seed);
    let throws = (0..node.count).map(|_| Throw::new(node, size[1], &mut random));
    throws.filter_map(|throw| throw.piece(node, size)).collect()
}

/// Mulberry32, as the scripts' `random` counts.
pub(crate) struct Random(u32);

impl Random {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let seed = self.0;
        let mut mixed = (seed ^ (seed >> 15)).wrapping_mul(seed | 1);
        mixed ^= mixed.wrapping_add((mixed ^ (mixed >> 7)).wrapping_mul(mixed | 61));
        f64::from(mixed ^ (mixed >> 14)) / 4_294_967_296.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn burst(seconds: f64) -> Confetti {
        Confetti {
            seconds,
            seed: 7,
            count: 300,
            origin: [0.5, 0.7],
            angle: 90.0,
            spread: 70.0,
            velocity: 1.6,
            size: 1.5,
            colors: vec![Color([1.0; 4]), Color([1.0, 0.0, 0.0, 1.0])],
        }
    }

    #[test]
    fn confetti_rises_falls_and_goes_away() {
        let size = [1920.0, 1080.0];
        assert!(confetti(&burst(-0.1), size).is_empty());
        let middle = |seconds| {
            let pieces = confetti(&burst(seconds), size);
            let sum: f64 = pieces.iter().map(|piece| piece.place.as_coeffs()[5]).sum();
            sum / pieces.len() as f64
        };
        assert!((middle(0.0) - 756.0).abs() < 1e-9);
        assert!(middle(0.4) < 600.0 && middle(1.5) > middle(0.6));
        assert!(confetti(&burst(LIFE), size).is_empty());
        assert_eq!(confetti(&burst(0.5), size), confetti(&burst(0.5), size));
    }
}
