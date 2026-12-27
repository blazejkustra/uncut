use std::fmt;
use std::sync::{Arc, LazyLock};

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use super::HOP;

const PIECE: usize = 2 * HOP;
/// Two pieces, so that what goes beyond an end of one doesn't come in at the other.
const LENGTH: usize = 2 * PIECE;

/// How far a piece may lie from where it belongs.
pub const FARTHEST: i64 = HOP as i64 / 2;
/// What of a full likeness a piece that far away loses.
const DISTANCE_COSTS: f32 = 0.5;
/// Quieter than this, the mean square of a piece is silence.
const SILENCE: f64 = 1e-9;
/// A piece with less than this of the sound around it is judged as if it had as much: what the
/// transform makes of it is rounding.
const FAINT: f64 = 1e-9;

type Plans = (Arc<dyn RealToComplex<f32>>, Arc<dyn ComplexToReal<f32>>);

static PLANS: LazyLock<Plans> = LazyLock::new(|| {
    let mut planner = RealFftPlanner::new();
    (
        planner.plan_fft_forward(LENGTH),
        planner.plan_fft_inverse(LENGTH),
    )
});

/// Finds where a piece of sound goes on best from another one.
pub struct Matcher {
    forward: Arc<dyn RealToComplex<f32>>,
    backward: Arc<dyn ComplexToReal<f32>>,
    sound: Vec<f32>,
    last: Vec<Complex<f32>>,
    coming: Vec<Complex<f32>>,
    product: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// By how far one is moved against the other, how much they are alike.
    alike: Vec<f32>,
}

impl fmt::Debug for Matcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Matcher").finish_non_exhaustive()
    }
}

impl Default for Matcher {
    fn default() -> Self {
        let (forward, backward) = PLANS.clone();
        let room = forward.get_scratch_len().max(backward.get_scratch_len());
        Self {
            sound: forward.make_input_vec(),
            last: forward.make_output_vec(),
            coming: forward.make_output_vec(),
            product: forward.make_output_vec(),
            scratch: vec![Complex::default(); room],
            alike: backward.make_output_vec(),
            forward,
            backward,
        }
    }
}

impl Matcher {
    /// By how much to move a piece from where it belongs, so that it goes on from the last one.
    /// `last` is what would follow that one, a hop long. `coming` is two hops of the sound, from
    /// the first place on that the piece may begin at. In silence it stays where it belongs.
    pub fn best_move(&mut self, last: &[[f32; 2]], coming: &[[f32; 2]]) -> i64 {
        self.correlate(last, coming);
        // What is left of it is a rounding error.
        self.product[0].im = 0.0;
        self.product[LENGTH / 2].im = 0.0;
        self.backward
            .process_with_scratch(&mut self.product, &mut self.alike, &mut self.scratch)
            .expect("buffers of the plan's lengths");
        self.most_alike(power(last), coming)
    }

    fn correlate(&mut self, last: &[[f32; 2]], coming: &[[f32; 2]]) {
        let mut transform = |from: &[[f32; 2]], into: &mut Vec<Complex<f32>>| {
            self.sound.fill(0.0);
            for (place, sides) in self.sound.iter_mut().zip(from) {
                *place = stronger(*sides);
            }
            self.forward
                .process_with_scratch(&mut self.sound, into, &mut self.scratch)
                .expect("buffers of the plan's lengths");
        };
        transform(last, &mut self.last);
        transform(coming, &mut self.coming);
        let pairs = self.last.iter().zip(&self.coming);
        for (product, (last, coming)) in self.product.iter_mut().zip(pairs) {
            *product = last.conj() * coming;
        }
    }

    fn most_alike(&self, last: f64, coming: &[[f32; 2]]) -> i64 {
        let silence = SILENCE * HOP as f64;
        let faint = silence.max(FAINT * power(coming));
        let last = last.max(silence);
        let mut there = power(&coming[..HOP]);
        let mut best = (0, 0.0);
        for (place, moved) in (-FARTHEST..=FARTHEST).enumerate() {
            let loudness = (last * there.max(faint)).sqrt() as f32;
            let alike = self.alike[place] / LENGTH as f32 / loudness;
            let distance = moved as f32 / FARTHEST as f32;
            let score = alike * (1.0 - DISTANCE_COSTS * distance * distance);
            if score > best.1 {
                best = (moved, score);
            }
            if place < HOP {
                there += square(coming[place + HOP]) - square(coming[place]);
            }
        }
        best.0
    }
}

fn power(sound: &[[f32; 2]]) -> f64 {
    sound.iter().copied().map(square).sum()
}

fn square(sides: [f32; 2]) -> f64 {
    f64::from(stronger(sides)).powi(2)
}

fn stronger([left, right]: [f32; 2]) -> f32 {
    if left.abs() >= right.abs() {
        left
    } else {
        right
    }
}
