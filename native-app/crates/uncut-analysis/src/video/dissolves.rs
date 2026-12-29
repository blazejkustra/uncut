//! Where one shot is cut to the next or dissolves into it. In the middle of a dissolve the picture is a mix of one
//! before it and one after it that have nothing in common, and it has less contrast than both. In a
//! dip through white or black it's brighter or darker than both.

use std::collections::VecDeque;
use std::ops::Range;

use super::{HEIGHT, WIDTH};

/// Half the lengths of the dissolves that are looked for, in frames.
const HALVES: [usize; 7] = [4, 6, 9, 13, 18, 25, 36];
const LONGEST: usize = HALVES[HALVES.len() - 1];
/// How many pixels are one, along a side: for the contrast, and for the colours of the mix.
const FINE: usize = 2;
const COARSE: usize = 8;
/// How far apart the pictures at both ends are at least, from 0 to 255.
const LEAST_APART: f64 = 8.0;
/// Two shots that look more alike than this may be one that moves.
const MOST_ALIKE: f64 = 0.5;
/// How far a mix may be from what it should be, with the contrast it may have left.
const LIMITS: [(f64, f64); 2] = [(0.33, 0.7), (0.25, 0.8)];
/// Frames this close belong to one dissolve.
const SAME: usize = 8;
/// A picture with less variance than this is of one colour.
const FLAT: f64 = 20.0;
/// A dip between two shots is this much brighter or darker than both, nearly white or black, and
/// takes at most this many frames to either side.
const DIP: f64 = 40.0;
const NEARLY_WHITE: f64 = 200.0;
const NEARLY_BLACK: f64 = 25.0;
const LONGEST_DIP: usize = 9;
/// Two shots that are both bright or both dark can be this close at a cut between them.
const LEAST_JUMP: f64 = 4.0;
const MOST_ALIKE_AT_JUMP: f64 = 0.4;
/// It's this many times the step from the frame before and to the one after.
const STANDS_OUT: f64 = 3.0;

struct Small {
    coarse: Vec<f32>,
    /// Around its mean.
    fine: Vec<f32>,
    level: f64,
    variance: f64,
}

impl Small {
    fn of(pixels: &[u8]) -> Self {
        let mut fine = shrunk(pixels, FINE);
        let mean = fine.iter().sum::<f32>() / fine.len() as f32;
        fine.iter_mut().for_each(|value| *value -= mean);
        Self {
            coarse: shrunk(pixels, COARSE),
            level: f64::from(mean),
            variance: together(&fine, &fine),
            fine,
        }
    }

    /// How much brighter or darker than both it is, when it's nearly white or black.
    fn beyond(&self, one: &Self, other: &Self) -> f64 {
        if self.level > NEARLY_WHITE {
            self.level - one.level.max(other.level)
        } else if self.level < NEARLY_BLACK {
            one.level.min(other.level) - self.level
        } else {
            0.0
        }
    }

    fn away(&self, other: &Self) -> f64 {
        mean_of(self.coarse.iter().zip(&other.coarse).map(|(a, b)| a - b))
    }

    fn likeness(&self, other: &Self) -> f64 {
        together(&self.fine, &other.fine) / (self.variance * other.variance + 1e-3).sqrt()
    }

    /// How much of it is the picture after.
    fn share_of(&self, before: &Self, after: &Self) -> f64 {
        let ends = before.coarse.iter().zip(&after.coarse);
        let (mut along, mut whole) = (0.0, 0.0);
        for (now, (before, after)) in self.coarse.iter().zip(ends) {
            along += (now - before) * (after - before);
            whole += (after - before).powi(2);
        }
        f64::from(along / whole.max(1e-3))
    }

    fn away_from_mix(&self, before: &Self, after: &Self, share: f32) -> f64 {
        let ends = before.coarse.iter().zip(&after.coarse);
        let mixed = ends.map(|(before, after)| before + (after - before) * share);
        mean_of(
            self.coarse
                .iter()
                .zip(mixed)
                .map(|(now, mixed)| now - mixed),
        )
    }
}

fn shrunk(pixels: &[u8], by: usize) -> Vec<f32> {
    let width = WIDTH / by;
    let mut sums = vec![0_f32; width * (HEIGHT / by)];
    for (at, pixel) in pixels.iter().enumerate() {
        let (x, y) = (at % WIDTH / by, at / WIDTH / by);
        sums[y * width + x] += f32::from(*pixel);
    }
    let count = (by * by) as f32;
    sums.iter().map(|sum| sum / count).collect()
}

fn mean_of(differences: impl ExactSizeIterator<Item = f32>) -> f64 {
    let count = differences.len() as f64;
    f64::from(differences.map(f32::abs).sum::<f32>()) / count
}

fn together(one: &[f32], other: &[f32]) -> f64 {
    let sum: f32 = one.iter().zip(other).map(|(a, b)| a * b).sum();
    f64::from(sum) / one.len() as f64
}

/// A frame that looks like the middle of a dissolve.
#[derive(Clone, Copy)]
struct Hit {
    frame: usize,
    /// The first frame that is more of the next shot.
    changes: usize,
    /// How far it is from a perfect one.
    off: f64,
}

#[derive(Default)]
pub(super) struct Dissolves {
    frames: VecDeque<Small>,
    /// How many frames came before the ones that are kept.
    gone: usize,
    looked: usize,
    last: Option<Hit>,
    best: Vec<Hit>,
    jumps: Vec<Jump>,
}

/// A cut between two shots, with the first frame of the second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Jump {
    pub frame: usize,
    /// How different the two are, from 0 to 100.
    pub score: f64,
}

impl Dissolves {
    pub fn add(&mut self, pixels: &[u8]) {
        self.frames.push_back(Small::of(pixels));
        if self.frames.len() > 2 * LONGEST + 1 {
            self.frames.pop_front();
            self.gone += 1;
        }
        if self.end() > self.looked + LONGEST {
            self.look();
        }
    }

    /// The cuts, and the first frame after the middle of each dissolve.
    pub fn found(mut self) -> (Vec<Jump>, Vec<usize>) {
        while self.looked < self.end() {
            self.look();
        }
        let changes = self.best.iter().map(|hit| hit.changes).collect();
        (self.jumps, changes)
    }

    fn end(&self) -> usize {
        self.gone + self.frames.len()
    }

    fn look(&mut self) {
        let at = self.looked - self.gone;
        self.looked += 1;
        self.jumps.extend(self.jump(at));
        let hits = HALVES.iter().filter_map(|half| self.hit(at, *half));
        let Some(hit) = hits.min_by(|one, other| one.off.total_cmp(&other.off)) else {
            return;
        };
        let goes_on = self.last.is_some_and(|last| hit.frame - last.frame <= SAME);
        match self.best.last_mut().filter(|_| goes_on) {
            Some(best) if hit.off < best.off => *best = hit,
            Some(_) => {}
            None => self.best.push(hit),
        }
        self.last = Some(hit);
    }

    fn jump(&self, at: usize) -> Option<Jump> {
        let step = |from: usize| Some(self.frames.get(from)?.away(self.frames.get(from + 1)?));
        let last = at.checked_sub(1)?;
        let around = step(last.checked_sub(1)?)?.max(step(at)?);
        let apart = step(last)?;
        let is_jump = apart > LEAST_JUMP.max(STANDS_OUT * around)
            && !self.is_flat(last)
            && !self.is_flat(at)
            && self.frames[last].likeness(&self.frames[at]) < MOST_ALIKE_AT_JUMP;
        is_jump.then(|| Jump {
            frame: self.gone + at,
            score: apart * 100.0 / 255.0,
        })
    }

    fn hit(&self, at: usize, half: usize) -> Option<Hit> {
        let before = self.frames.get(at.checked_sub(half)?)?;
        let after = self.frames.get(at + half)?;
        if before.away(after) < LEAST_APART || before.likeness(after) > MOST_ALIKE {
            return None;
        }
        self.dip(at, half).or_else(|| self.mix(at, half))
    }

    fn dip(&self, at: usize, half: usize) -> Option<Hit> {
        let (before, after) = (&self.frames[at - half], &self.frames[at + half]);
        let beyond = self.frames[at].beyond(before, after);
        let is_next = |frame: &usize| {
            let now = &self.frames[*frame];
            now.likeness(after) > now.likeness(before)
        };
        (half <= LONGEST_DIP && beyond > DIP).then(|| Hit {
            frame: self.gone + at,
            changes: self.gone + (at - half..at + half).find(is_next).unwrap_or(at),
            off: -beyond,
        })
    }

    fn mix(&self, at: usize, half: usize) -> Option<Hit> {
        let (before, after) = (&self.frames[at - half], &self.frames[at + half]);
        let apart = before.away(after);
        let quarter = half / 2;
        let mixes = [at - quarter, at, at + quarter].map(|one| {
            let share = (one + half - at) as f32 / (2 * half) as f32;
            self.frames[one].away_from_mix(before, after, share) / apart
        });
        let mix = mixes.into_iter().fold(0.0, f64::max);
        let contrast = (before.variance + after.variance) / 2.0;
        let left = self.frames[at].variance / (contrast + 1e-3);
        let is_one = LIMITS
            .iter()
            .any(|(most_off, most_left)| mix < *most_off && left < *most_left);
        let frame = self.gone + at;
        is_one.then(|| Hit {
            frame,
            changes: match (self.is_flat(at - half), self.is_flat(at + half)) {
                (true, false) => self.gone + self.last_flat(at - half..at),
                (false, true) => self.gone + self.first_flat(at..at + half),
                _ => frame,
            },
            off: mix + left + 2.0 * (self.frames[at].share_of(before, after) - 0.5).abs(),
        })
    }

    fn last_flat(&self, mut frames: Range<usize>) -> usize {
        let last = frames.end;
        frames.rfind(|at| self.is_flat(*at)).unwrap_or(last)
    }

    fn first_flat(&self, mut frames: Range<usize>) -> usize {
        let last = frames.end;
        frames.find(|at| self.is_flat(*at)).unwrap_or(last)
    }

    fn is_flat(&self, at: usize) -> bool {
        self.frames[at].variance < FLAT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shapes that have nothing in common with those of another seed.
    fn picture(seed: usize, moved: usize) -> Vec<f64> {
        let block = |x: usize, y: usize| {
            let mixed = (x * 7919 + y * 104_729 + seed * 1_299_709).wrapping_mul(2_654_435_761);
            40.0 + ((mixed >> 13) % 176) as f64
        };
        let place = |at: usize| ((at % WIDTH + moved) / 16, at / WIDTH / 12);
        let pixels = (0..WIDTH * HEIGHT).map(place);
        pixels.map(|(x, y)| block(x, y)).collect()
    }

    fn mixed(before: &[f64], after: &[f64], share: f64) -> Vec<u8> {
        let mix = |(before, after): (&f64, &f64)| before + (after - before) * share;
        before
            .iter()
            .zip(after)
            .map(|ends| mix(ends) as u8)
            .collect()
    }

    fn found(frames: impl Iterator<Item = Vec<u8>>) -> Vec<usize> {
        let mut dissolves = Dissolves::default();
        frames.for_each(|frame| dissolves.add(&frame));
        dissolves.found().1
    }

    #[test]
    fn a_dissolve_changes_in_its_middle_and_a_cut_or_a_pan_is_none() {
        let share = |frame: usize, length: f64| ((frame as f64 - 100.0) / length).clamp(0.0, 1.0);
        let faint: Vec<f64> = picture(2, 0).iter().map(|it| 90.0 + it / 4.0).collect();
        let into_faint = found((0..260).map(|at| mixed(&picture(1, 0), &faint, share(at, 30.0))));
        assert!(matches!(into_faint[..], [113..=117]), "{into_faint:?}");
        let dissolve = |length: f64| {
            found(
                (0..260)
                    .map(|at| mixed(&picture(1, at / 8), &picture(2, at / 8), share(at, length))),
            )
        };
        for length in [10.0, 24.0, 60.0] {
            let changes = dissolve(length);
            assert_eq!(changes.len(), 1, "{length}: {changes:?}");
            let away = changes[0] as f64 - (100.0 + length / 2.0);
            assert!(away.abs() <= 2.0, "{length}: {changes:?}");
        }
        assert!(dissolve(0.5).is_empty());
        assert!(found((0..200).map(|at| mixed(&picture(1, at), &picture(1, at), 0.0))).is_empty());
    }

    #[test]
    fn a_shot_that_fades_in_begins_where_it_is_dark() {
        let black = vec![0.0; WIDTH * HEIGHT];
        let share = |frame: usize| ((frame as f64 - 50.0) / 30.0).clamp(0.0, 1.0);
        let changes = found((0..150).map(|at| mixed(&black, &picture(3, 0), share(at))));
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert!((45..=55).contains(&changes[0]), "{changes:?}");
    }

    #[test]
    fn a_dip_through_white_is_one_change_and_a_flash_in_a_shot_is_none() {
        let flash = |frame: usize| (1.0 - (frame as f64 - 100.0).abs() / 5.0).max(0.0) * 0.8;
        let white = vec![255.0; WIDTH * HEIGHT];
        let through = |next: usize| {
            let shot = |frame| picture(if frame < 100 { 1 } else { next }, 0);
            found((0..200).map(|at| mixed(&shot(at), &white, flash(at))))
        };
        assert_eq!(through(2), [100]);
        assert!(through(1).is_empty());
    }

    #[test]
    fn a_cut_between_two_bright_shots_is_found() {
        let bright = |seed| picture(seed, 0).iter().map(|it| 200.0 + it / 5.0).collect();
        let shots: [Vec<f64>; 2] = [bright(1), bright(2)];
        let mut dissolves = Dissolves::default();
        (0..100).for_each(|at| dissolves.add(&mixed(&shots[at / 60], &shots[0], 0.0)));
        let (jumps, _) = dissolves.found();
        assert_eq!(jumps.len(), 1, "{jumps:?}");
        assert_eq!(jumps[0].frame, 60);
    }
}
