use uncut_core::same_sound::SameSound;

use super::search::{Peak, Piece, Search};
use super::trace::RATE;

/// Fewer pieces don't show how fast a clock runs.
const LEAST_SPOTS: usize = 3;
/// A pace counts when it is this many times what it may be off by.
const CERTAIN: f64 = 4.0;
/// Closer than this no spot can be measured, in seconds.
const FINEST: f64 = 0.0005;

/// A moment of the short sound and how much later it is in the long one, in seconds.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    pub at: f64,
    pub lag: f64,
}

impl Spot {
    /// The top of the curve through a peak and its neighbours.
    pub fn between_moments(
        search: &Search,
        piece: &Piece,
        (from, to): (usize, usize),
        top: Peak,
    ) -> Self {
        let beside = |lag| {
            let height = search.at_part((from, to), lag);
            height.map_or(0.0, |height| height / piece.usual)
        };
        let (before, after) = (beside(top.lag - 1), beside(top.lag + 1));
        let bend = before - 2.0 * top.height + after;
        let past = if bend < 0.0 {
            0.5 * (before - after) / bend
        } else {
            0.0
        };
        Self {
            at: (from + to) as f64 / 2.0 / RATE,
            lag: (top.lag as f64 + f64::from(past)) / RATE,
        }
    }
}

/// The line that is nearest to the spots. Without a pace when it can't be told from none.
pub(super) fn line_through(spots: &[Spot]) -> SameSound {
    let count = spots.len() as f64;
    let mean = |value: fn(&Spot) -> f64| spots.iter().map(value).sum::<f64>() / count;
    let (at, lag) = (mean(|it| it.at), mean(|it| it.lag));
    let level = SameSound {
        offset: lag,
        pace: 0.0,
    };
    if spots.len() < LEAST_SPOTS {
        return level;
    }
    let width: f64 = spots.iter().map(|it| (it.at - at).powi(2)).sum();
    let slope: f64 = spots.iter().map(|it| (it.at - at) * (it.lag - lag)).sum();
    let pace = slope / width;
    let rest = spots
        .iter()
        .map(|it| (it.lag - lag - pace * (it.at - at)).powi(2));
    let spread = (rest.sum::<f64>() / (count - 2.0)).sqrt().max(FINEST);
    if pace.abs() < CERTAIN * spread / width.sqrt() {
        return level;
    }
    SameSound {
        offset: lag - pace * at,
        pace,
    }
}
