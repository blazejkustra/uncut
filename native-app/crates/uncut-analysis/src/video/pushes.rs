//! Where one picture pushes the other out: a slide show does it, and so does a camera that turns
//! away quickly. The picture stands or drifts, runs at least most of its length aside, and stands
//! again.

use super::correlator::Motion;
use super::{HEIGHT, WIDTH};

/// Less than this is no push, as a share of the picture along the move.
const LEAST_TRAVEL: f64 = 0.7;
/// The most seconds that a push takes.
const LONGEST: f64 = 1.8;
/// A picture that moves by fewer pixels from one frame to the next only drifts.
const DRIFT: f64 = 1.0;
/// Frames that are there twice stand still in the middle of a push.
const MOST_STILL: usize = 2;

/// The first frame of each new picture that is more than half in. `moves` has none at a cut and
/// where nothing matches.
pub(super) fn pushes(moves: &[Option<Motion>], times: &[f64]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < moves.len() {
        let end = end_of_run(moves, at);
        if end > at && times[end - 1] - times[at] <= LONGEST {
            found.extend(middle_of(&moves[at..end]).map(|middle| at + middle));
        }
        at = end.max(at + 1);
    }
    found
}

fn is_running(motion: &Motion) -> bool {
    motion.x.abs().max(motion.y.abs()) >= DRIFT
}

fn end_of_run(moves: &[Option<Motion>], from: usize) -> usize {
    let mut end = from;
    for (at, motion) in moves.iter().enumerate().skip(from) {
        let Some(motion) = motion else {
            break;
        };
        if is_running(motion) {
            end = at + 1;
        } else if at >= end + MOST_STILL {
            break;
        }
    }
    end
}

fn middle_of(run: &[Option<Motion>]) -> Option<usize> {
    let side = |of: fn(&Motion) -> f64, length: usize| {
        let steps: Vec<f64> = run.iter().map(|it| it.as_ref().map_or(0.0, of)).collect();
        let whole: f64 = steps.iter().sum();
        (whole.abs() >= LEAST_TRAVEL * length as f64).then_some(())?;
        let mut gone = 0.0;
        steps.iter().position(|step| {
            gone += step;
            gone / whole >= 0.5
        })
    };
    side(|it| it.x, WIDTH).or_else(|| side(|it| it.y, HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frames that follow at 30 a second, by the pixels they move along x.
    fn found(steps: impl Iterator<Item = f64>) -> Vec<usize> {
        let moves: Vec<_> = steps
            .map(|x| {
                Some(Motion {
                    x,
                    y: 0.0,
                    likeness: 0.8,
                })
            })
            .collect();
        let times: Vec<f64> = (0..moves.len()).map(|at| at as f64 / 30.0).collect();
        pushes(&moves, &times)
    }

    #[test]
    fn a_push_changes_in_its_middle_and_a_pan_or_a_shake_is_none() {
        let push = |at: usize| match at {
            100..130 if at % 5 == 4 => 0.0,
            100..130 => -5.4,
            _ => -0.3,
        };
        let middle = found((0..300).map(push));
        assert!(matches!(middle[..], [112..=117]), "{middle:?}");
        let pan = |at: usize| if at < 100 { 0.0 } else { 3.0 };
        assert!(found((0..300).map(pan)).is_empty());
        let shake = |at: usize| if at % 16 < 8 { 9.0 } else { -9.0 };
        assert!(found((0..40).map(shake)).is_empty());
        let nudge = |at: usize| if (100..110).contains(&at) { 6.0 } else { 0.0 };
        assert!(found((0..200).map(nudge)).is_empty());
    }
}
