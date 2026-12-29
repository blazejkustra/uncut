//! Which codes are kept after each look. The first looks fill the two coarse codebooks: the surest
//! guesses stay, most of them at the end, and some earlier ones are asked again.

use std::cmp::Ordering;

use super::MASK;

/// Few codes at the beginning, most in the last looks.
const SHIFT: f32 = 0.1;
/// The first codebook is filled before the second.
const BOOK_PENALTY: f64 = 5.0;
const TEMPERATURE: f64 = 5.0;
const ASKED_AGAIN: f64 = 0.25;
const COARSE_BOOKS: usize = 2;
/// The fine books that their first look fills.
const FIRST_BOOKS: usize = 2;

/// By book and frame.
pub(super) struct Guess {
    pub best: Vec<u32>,
    pub confidence: Vec<f32>,
}

/// The same numbers as the generator of Reverb's own runner, so that a seed means one take.
pub(super) struct Random(u32);

impl Random {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(1_831_565_813);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }

    fn gumbel(&mut self) -> f64 {
        -(-(self.next() + 1e-10).ln() + 1e-10).ln()
    }
}

/// How many codes each look keeps.
fn schedule(steps: usize, frames: usize) -> Vec<usize> {
    let points = steps + 1;
    let step = f64::from((1.0 / steps as f64) as f32);
    let point = |at: usize| {
        let x = if at < points / 2 {
            (step * at as f64) as f32
        } else {
            (1.0 - step * (points - 1 - at) as f64) as f32
        };
        f64::from((SHIFT * x) / (1.0 - 0.9_f32 * x))
    };
    let share = |at: usize| (2 * frames) as f64 * (point(at + 1) - point(at));
    (0..steps).map(|at| share(at).ceil() as usize).collect()
}

fn highest(scores: &[f64], count: usize, is_wanted: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut wanted: Vec<usize> = (0..scores.len()).filter(|at| is_wanted(*at)).collect();
    let higher = |a: &usize, b: &usize| {
        scores[*b]
            .partial_cmp(&scores[*a])
            .unwrap_or(Ordering::Equal)
    };
    wanted.sort_by(higher);
    wanted.truncate(count);
    wanted
}

pub(super) fn commit(
    codes: &mut [u32],
    frames: usize,
    guess: &Guess,
    step: usize,
    steps: usize,
    random: &mut Random,
) {
    let slots = COARSE_BOOKS * frames;
    let is_last = step + 1 == steps;
    let was_known: Vec<bool> = codes[..slots].iter().map(|code| *code != MASK).collect();
    let masked = was_known.iter().filter(|known| !**known).count();
    let count = if is_last {
        masked
    } else {
        masked.min(schedule(steps, frames)[step])
    };
    let scores: Vec<f64> = (0..slots)
        .map(|at| {
            let penalty = BOOK_PENALTY * (at / frames) as f64;
            (f64::from(guess.confidence[at]) - penalty) / TEMPERATURE + random.gumbel()
        })
        .collect();
    for at in highest(&scores, count, |at| !was_known[at]) {
        codes[at] = guess.best[at];
    }
    if is_last {
        return;
    }
    let again = (ASKED_AGAIN * count as f64).round_ties_even() as usize;
    let doubts: Vec<f64> = guess
        .confidence
        .iter()
        .map(|sure| -f64::from(*sure))
        .collect();
    for at in highest(&doubts, again, |at| was_known[at]) {
        codes[at] = MASK;
    }
}

pub(super) fn fill_first(codes: &mut [u32], frames: usize, guess: &Guess) {
    let part = ..FIRST_BOOKS * frames;
    codes[COARSE_BOOKS * frames..][part].copy_from_slice(&guess.best[part]);
}

pub(super) fn fill_rest(codes: &mut [u32], frames: usize, guess: &Guess) {
    let part = FIRST_BOOKS * frames..;
    codes[COARSE_BOOKS * frames..][part.clone()].copy_from_slice(&guess.best[part]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_looks_fill_every_frame() {
        let frames = 40;
        let mut codes = vec![MASK; 8 * frames];
        let mut random = Random::new(7);
        for step in 0..8 {
            let guess = Guess {
                best: (0..2 * frames as u32).collect(),
                confidence: (0..2 * frames).map(|at| -(at as f32) / 9.0).collect(),
            };
            commit(&mut codes, frames, &guess, step, 8, &mut random);
        }
        assert!(codes[..2 * frames].iter().all(|code| *code != MASK));
        assert!(codes[2 * frames..].iter().all(|code| *code == MASK));
        assert_eq!(schedule(8, 100).iter().sum::<usize>().div_ceil(210), 1);
    }
}
