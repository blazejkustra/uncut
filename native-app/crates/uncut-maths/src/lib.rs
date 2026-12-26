//! The maths shared by the engine, the drawing nodes and the scripts.

mod ease;
mod for_c;
mod keys;
mod spring;

pub use ease::Ease;
pub use keys::{Key, KeyCurve, Pace};
pub use spring::{FittedSpring, Spring, SpringState};

/// The value `share` (0 to 1) of the way from one to another.
pub fn mix(from: f64, to: f64, share: f64) -> f64 {
    from + (to - from) * share
}
