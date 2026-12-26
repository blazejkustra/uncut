use std::f64::consts::TAU;

use super::params::Params;
use crate::clip_box::Size;

/// How much of the offset a shaken picture is zoomed in by, so that its edges never show.
const SHAKE_ZOOM: f64 = 2.1;

/// A picture that shakes as if held in a hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shake {
    /// The furthest it goes to a side.
    pub amount: f64,
    /// Swings a second.
    pub speed: f64,
}

impl Shake {
    pub(super) fn new(params: Params) -> Self {
        Self {
            amount: params.number("amount", 1.0..=80.0, 12.0),
            speed: params.number("speed", 0.5..=8.0, 3.0),
        }
    }

    /// The offset to the right and down, `seconds` after the clip's start.
    pub fn offset_at(&self, seconds: f64) -> (f64, f64) {
        let turn = TAU * self.speed * seconds;
        let swing = |fast: f64, fast_phase: f64, slow: f64, slow_phase: f64| {
            let large = 0.6 * libm::sin(fast * turn + fast_phase);
            self.amount * (large + 0.4 * libm::sin(slow * turn + slow_phase))
        };
        (swing(1.0, 0.3, 2.37, 1.7), swing(1.13, 2.1, 2.91, 0.4))
    }

    /// How much larger the picture is drawn, so that its edges never show.
    pub fn zoom(&self, picture: Size) -> f64 {
        let side = f64::min(picture.width, picture.height).max(1.0);
        1.0 + SHAKE_ZOOM * self.amount / side
    }

    /// The top left corner, in whole pixels, of what shows of a picture drawn larger. `scale` is
    /// the pixels of that picture per canvas pixel.
    pub fn window_at(&self, seconds: f64, shown: Size, zoomed: Size, scale: f64) -> (f64, f64) {
        let (x, y) = self.offset_at(seconds);
        let corner = |spare: f64, offset: f64| {
            let corner = (spare / 2.0 + offset * scale + 0.5).floor();
            corner.max(0.0).min(spare)
        };
        (
            corner(zoomed.width - shown.width, x),
            corner(zoomed.height - shown.height, y),
        )
    }
}

/// A picture that grows and shrinks in time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    pub amount: f64,
    /// Seconds from one start to the next.
    pub period: f64,
}

impl Pulse {
    pub(super) fn new(params: Params) -> Self {
        Self {
            amount: params.number("amount", 0.02..=0.4, 0.08),
            period: params.number("period", 0.25..=4.0, 1.0),
        }
    }

    /// The zoom `seconds` after the clip's start.
    pub fn zoom_at(&self, seconds: f64) -> f64 {
        1.0 + self.amount * (0.5 - 0.5 * libm::cos(TAU * seconds / self.period))
    }
}
