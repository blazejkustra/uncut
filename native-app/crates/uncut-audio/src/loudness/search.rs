use uncut_core::sound::limiter_ceiling_db;
use uncut_media::Cancel;
use uncut_model::Project;

use super::MixBlocks;
use super::meter::{Loudness, LoudnessMeter};
use crate::master::{LIMITER_MARGIN_DB, MasterChain};
use crate::{BLOCK, Block};

const LARGEST_GAIN_DB: f64 = 40.0;
/// So often the result of a gain is measured through the limiter, or until it is this close.
const CHECKS: usize = 6;
const CLOSE_ENOUGH_LU: f64 = 0.2;

/// The gain that brings a mix to a target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoudnessGain {
    pub gain_db: f64,
    /// Of the mix with this gain, through the limiter.
    pub lufs: f64,
    /// Of the mix itself.
    pub mix_lufs: f64,
}

/// A gain and the loudness it leads to.
#[derive(Clone, Copy, Debug)]
struct Point {
    gain_db: f64,
    lufs: f64,
}

/// What has been measured on the way to a target.
#[derive(Debug, Default)]
struct Search {
    target: f64,
    below: Option<Point>,
    above: Option<Point>,
    last: Option<Point>,
}

/// None for silence, and once it is cancelled. The limiter takes loudness away where it works, so
/// then the gain is found by trying: every one that is tried is measured, and the closest is taken.
pub fn find_loudness_gain(
    project: &Project,
    target_lufs: f64,
    mix: &mut dyn MixBlocks,
    cancel: &Cancel,
) -> Option<LoudnessGain> {
    let own = measure(mix, cancel, |_| {})?;
    let first = clamped(target_lufs - own.lufs);
    let ceiling = limiter_ceiling_db(project);
    let is_limited =
        ceiling.is_some_and(|ceiling| own.true_peak_db + first > ceiling - LIMITER_MARGIN_DB);
    let closest = if is_limited {
        Search::new(target_lufs).run(first, |gain_db| {
            let mut master = MasterChain::new(project);
            master.set_loudness_gain(gain_db);
            master.reset();
            Some(measure(mix, cancel, |block| master.process(block))?.lufs)
        })
    } else {
        Some(Point {
            gain_db: first,
            lufs: own.lufs + first,
        })
    };
    let Point { gain_db, lufs } = closest.filter(|_| !cancel.is_cancelled())?;
    Some(LoudnessGain {
        gain_db,
        lufs,
        mix_lufs: own.lufs,
    })
}

fn measure(
    mix: &mut dyn MixBlocks,
    cancel: &Cancel,
    mut change: impl FnMut(&mut Block),
) -> Option<Loudness> {
    let mut meter = LoudnessMeter::default();
    let mut block = [[0.0; 2]; BLOCK];
    mix.rewind();
    while mix.next(&mut block) {
        if cancel.is_cancelled() {
            return None;
        }
        change(&mut block);
        meter.add(&block);
    }
    meter.loudness()
}

fn clamped(gain_db: f64) -> f64 {
    let gain_db = gain_db.clamp(-LARGEST_GAIN_DB, LARGEST_GAIN_DB);
    (gain_db * 100.0).round() / 100.0
}

impl Search {
    fn new(target: f64) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    fn run(mut self, first: f64, mut lufs_at: impl FnMut(f64) -> Option<f64>) -> Option<Point> {
        let mut gain_db = first;
        let mut closest: Option<Point> = None;
        for _ in 0..CHECKS {
            let Some(lufs) = lufs_at(gain_db) else {
                break;
            };
            let point = Point { gain_db, lufs };
            let away = |point: &Point| (self.target - point.lufs).abs();
            if closest.is_none_or(|closest| away(&point) < away(&closest)) {
                closest = Some(point);
            }
            if away(&point) <= CLOSE_ENOUGH_LU {
                break;
            }
            gain_db = clamped(self.next_after(point));
        }
        closest
    }

    fn next_after(&mut self, point: Point) -> f64 {
        if point.lufs < self.target {
            let is_closer = |below: Point| point.gain_db > below.gain_db;
            if self.below.is_none_or(is_closer) {
                self.below = Some(point);
            }
        } else if self.above.is_none_or(|above| point.gain_db < above.gain_db) {
            self.above = Some(point);
        }
        let next = match (self.below, self.above) {
            (Some(below), Some(above)) => between(below, above, self.target),
            _ => point.gain_db + (self.target - point.lufs) / self.slope_to(point),
        };
        self.last = Some(point);
        next
    }

    /// How much louder the mix gets with each dB of gain. Never more than one.
    fn slope_to(&self, point: Point) -> f64 {
        let last = self.last.filter(|last| last.gain_db != point.gain_db);
        last.map_or(1.0, |last| {
            let slope = (point.lufs - last.lufs) / (point.gain_db - last.gain_db);
            slope.clamp(0.1, 1.0)
        })
    }
}

/// On the straight line from one to the other, or in the middle if that is too close to an end.
fn between(below: Point, above: Point, target: f64) -> f64 {
    let span = above.gain_db - below.gain_db;
    let share = (target - below.lufs) / (above.lufs - below.lufs);
    let share = if share > 0.1 && share < 0.9 {
        share
    } else {
        0.5
    };
    below.gain_db + share * span
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_brackets_its_target() {
        let limited = |gain_db: f64| -20.0 + gain_db.min(4.0) + (gain_db - 4.0).max(0.0) * 0.3;
        let mut tried = Vec::new();
        let found = Search::new(-14.0).run(6.0, |gain_db| {
            tried.push(gain_db);
            Some(limited(gain_db))
        });
        let found = found.unwrap();
        assert!((found.lufs + 14.0).abs() <= CLOSE_ENOUGH_LU, "{found:?}");
        assert!(tried.len() <= 4, "{tried:?}");
    }

    #[test]
    fn the_closest_is_taken_when_the_target_is_out_of_reach() {
        let mut count = 0;
        let found = Search::new(-5.0).run(10.0, |gain_db| {
            count += 1;
            Some((-20.0 + gain_db).min(-9.0 + gain_db / 100.0))
        });
        assert_eq!((count, found.unwrap().gain_db), (CHECKS, LARGEST_GAIN_DB));
    }
}
