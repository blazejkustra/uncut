use std::sync::LazyLock;

use crate::sinc::Sinc;

const REACH: usize = 16;
/// Looks at this many moments for each sample, the sample itself included.
const MOMENTS: usize = 4;

static BETWEEN: LazyLock<Sinc> = LazyLock::new(|| Sinc::new(1.0));

/// The highest level around each sample, between the samples too.
#[derive(Debug, Default)]
pub struct Peaks {
    /// The last `2 * REACH` samples, twice, so that they lie in a row from any of them on.
    recent: Recent,
}

#[derive(Debug)]
struct Recent {
    twice: [[f32; 2]; 4 * REACH],
    next: usize,
}

impl Default for Recent {
    fn default() -> Self {
        Self {
            twice: [[0.0; 2]; 4 * REACH],
            next: 0,
        }
    }
}

impl Recent {
    fn push(&mut self, sample: [f32; 2]) -> &[[f32; 2]] {
        self.twice[self.next] = sample;
        self.twice[self.next + 2 * REACH] = sample;
        self.next = (self.next + 1) % (2 * REACH);
        &self.twice[self.next..][..2 * REACH]
    }
}

impl Peaks {
    pub const DELAY: usize = REACH;

    /// Gives the sample from `DELAY` samples ago and the highest level from it up to the next one.
    pub fn next(&mut self, sample: [f32; 2]) -> ([f32; 2], f32) {
        let recent = self.recent.push(sample);
        let middle = recent[REACH - 1];
        let own = middle[0].abs().max(middle[1].abs());
        let between = (1..MOMENTS).map(|moment| {
            let [left, right] = BETWEEN.at(recent, moment as f64 / MOMENTS as f64);
            left.abs().max(right.abs())
        });
        (middle, between.fold(own, f32::max))
    }
}
