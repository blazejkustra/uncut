use std::fmt;

/// 100 ms.
const WINDOW: usize = 4800;
/// Quieter windows are all the same: −60 dB is silence in the app, too.
const SILENCE_DB: f64 = -60.0;
/// Offsets are looked for up to 50 ms either way.
const FARTHEST: isize = 2400;
/// Two places are as good as each other when they differ by less than this share.
const AS_GOOD: f64 = 1e-6;

/// How close a mix comes to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Likeness {
    /// The largest difference between the levels of a window on one side, in dB.
    pub level_db: f64,
    /// How much later it is, in samples.
    pub offset: isize,
    /// How many samples longer it is.
    pub longer: isize,
    /// The level of their difference under that of the expected mix, in dB.
    pub rest_db: f64,
}

impl fmt::Display for Likeness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:>6.3} dB {:>5} {:>7.1} dB",
            self.level_db, self.offset, self.rest_db
        )
    }
}

/// Levels are compared where the sounds lie on each other, as `offset` has its own limit: a click at
/// the border of two windows would else be in one of them here and in the other there.
pub fn compare(expected: &[[f32; 2]], mixed: &[[f32; 2]]) -> Likeness {
    let offset = offset(expected, mixed);
    let early = offset.min(0).unsigned_abs().min(expected.len());
    let late = offset.max(0).unsigned_abs().min(mixed.len());
    let (aligned, moved) = (&expected[early..], &mixed[late..]);
    let windows = aligned.chunks(WINDOW).zip(moved.chunks(WINDOW));
    let differences = windows.flat_map(|(expected, mixed)| {
        let count = expected.len().min(mixed.len());
        [0, 1].map(|side| {
            (level_db(&expected[..count], side) - level_db(&mixed[..count], side)).abs()
        })
    });
    Likeness {
        level_db: differences.fold(0.0, f64::max),
        offset,
        longer: mixed.len() as isize - expected.len() as isize,
        rest_db: rest_db(aligned, moved),
    }
}

fn level_db(window: &[[f32; 2]], side: usize) -> f64 {
    let energy: f64 = window.iter().map(|sample| power(sample[side])).sum();
    (10.0 * (energy / window.len() as f64).log10()).max(SILENCE_DB)
}

fn power(sample: f32) -> f64 {
    f64::from(sample) * f64::from(sample)
}

/// Where the two are most alike. Of places that are as good, the one nearest to none.
fn offset(expected: &[[f32; 2]], mixed: &[[f32; 2]]) -> isize {
    let here = difference_at(expected, mixed, 0, f64::INFINITY);
    let as_good = here * AS_GOOD;
    let mut best = (0, here);
    for away in 1..=FARTHEST {
        for offset in [away, -away] {
            let enough = best.1 - as_good;
            let difference = difference_at(expected, mixed, offset, enough);
            if difference < enough {
                best = (offset, difference);
            }
        }
    }
    best.0
}

/// The difference of every seventh sample when `mixed` is moved back by `offset`. Stops once that
/// is `enough`.
fn difference_at(expected: &[[f32; 2]], mixed: &[[f32; 2]], offset: isize, enough: f64) -> f64 {
    const STEP: usize = 7;
    let edge = FARTHEST.unsigned_abs();
    let end = expected.len().min(mixed.len()).saturating_sub(edge);
    let mut difference = 0.0;
    for at in (edge..end).step_by(STEP) {
        let moved = mixed[at.wrapping_add_signed(offset)];
        difference += power(expected[at][0] - moved[0]) + power(expected[at][1] - moved[1]);
        if difference >= enough {
            break;
        }
    }
    difference
}

fn rest_db(expected: &[[f32; 2]], mixed: &[[f32; 2]]) -> f64 {
    let pairs = expected.iter().flatten().zip(mixed.iter().flatten());
    let rest: f64 = pairs.map(|(a, b)| power(a - b)).sum();
    let whole: f64 = expected.iter().flatten().map(|side| power(*side)).sum();
    10.0 * (rest / whole).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tones(count: usize) -> Vec<[f32; 2]> {
        let tone =
            |k: usize, hertz: f64| (k as f64 * hertz * std::f64::consts::TAU / 48_000.0).sin();
        (0..count)
            .map(|k| {
                let swept = tone(k, 200.0 + k as f64 / 100.0);
                [swept as f32 * 0.5, tone(k, 330.0) as f32 * 0.2]
            })
            .collect()
    }

    #[test]
    fn the_same_sound_has_no_difference() {
        let sound = tones(24_000);
        let likeness = compare(&sound, &sound);
        assert_eq!(
            (likeness.level_db, likeness.offset, likeness.longer),
            (0.0, 0, 0)
        );
    }

    #[test]
    fn finds_a_shift_and_its_direction() {
        let sound = tones(24_000);
        let mut late = vec![[0.0; 2]; 37];
        late.extend(&sound[..sound.len() - 37]);
        assert_eq!(compare(&sound, &late).offset, 37);
        assert_eq!(compare(&late, &sound).offset, -37);
    }

    #[test]
    fn sees_one_side_that_is_louder() {
        let sound = tones(24_000);
        let louder: Vec<_> = sound.iter().map(|[l, r]| [*l, r * 1.122_018]).collect();
        assert!((compare(&sound, &louder).level_db - 1.0).abs() < 1e-3);
    }
}
