use std::fmt;
use std::sync::{Arc, LazyLock};

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use super::HOP;

const PIECE: usize = 2 * HOP;
/// Two pieces, so that what goes beyond an end of one doesn't come in at the other.
const LENGTH: usize = 2 * PIECE;

/// For a piece after one that lies too late: the farthest it may be moved back, and how late it may
/// then still lie itself.
const FARTHEST_BACK: f32 = 795.0;
const LATEST: f32 = 958.0;

type Plans = (Arc<dyn RealToComplex<f32>>, Arc<dyn ComplexToReal<f32>>);

static PLANS: LazyLock<Plans> = LazyLock::new(|| {
    let mut planner = RealFftPlanner::new();
    (
        planner.plan_fft_forward(LENGTH),
        planner.plan_fft_inverse(LENGTH),
    )
});

/// Finds where a piece of sound goes on best from another one.
///
/// The numbers above and the weights are fitted to the places that ffmpeg's atempo, which the app
/// exported with so far, takes its pieces of noise and voices from.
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
    /// By how much to move the coming piece, so that its first half goes with the last piece's
    /// second half. The last one lies `drift` after the place it belongs. None when nothing is
    /// alike, as in silence.
    pub fn best_move(&mut self, last: &[[f32; 2]], coming: &[[f32; 2]], drift: i64) -> Option<i64> {
        self.correlate(last, coming);
        // What is left of it is a rounding error.
        self.product[0].im = 0.0;
        self.product[LENGTH / 2].im = 0.0;
        self.backward
            .process_with_scratch(&mut self.product, &mut self.alike, &mut self.scratch)
            .expect("buffers of the plan's lengths");
        self.most_alike(drift as f32)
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

    fn most_alike(&self, drift: f32) -> Option<i64> {
        let hop = HOP as i64;
        let mut best = (None, 0.0);
        for moved in 1 - hop..=hop {
            let shift = (moved - hop).rem_euclid(LENGTH as i64) as usize;
            let score = self.alike[shift] * weight(moved as f32, drift);
            if score > best.1 {
                best = (Some(moved), score);
            }
        }
        best.0
    }
}

fn stronger([left, right]: [f32; 2]) -> f32 {
    if left.abs() >= right.abs() {
        left
    } else {
        right
    }
}

/// How much a move is worth: less the farther it takes the piece from where it belongs.
fn weight(moved: f32, drift: f32) -> f32 {
    let hop = HOP as f32;
    let late = drift + moved;
    if drift < 0.0 {
        (hop * hop - late * late).max(0.0) * (hop - moved)
    } else {
        let from_first = (FARTHEST_BACK + moved).max(0.0);
        let to_last = (LATEST - late).max(0.0);
        from_first.powf(0.63) * to_last.powf(1.55)
    }
}
