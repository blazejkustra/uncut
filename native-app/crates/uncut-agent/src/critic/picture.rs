//! What a small picture of a frame tells without a look at it: whether it is empty, whether it says
//! next to nothing, how much of it is one flat colour, and what changed since another one.

use crate::hosts::Sample;

/// Grey levels that a mark differs from the ground at least, and the share of the picture that
/// marks take in an empty one: a cursor or a speck.
const MARK: u8 = 12;
const EMPTY_SHARE: f64 = 0.015;
const EMPTY_MARKS: usize = 3;

/// A picture says next to nothing when so much of it is within these levels of one grey, and none
/// of the words on it are taller than that share of its height.
const THIN_SHARE: f64 = 0.9;
const THIN_LEVELS: usize = 20;
const THIN_TALL: f64 = 0.025;
/// How far a word stands out from the ground when it is so tiny that its letters melt into it, and
/// how wide it is at least, as a share of the shorter side. A cursor is narrower.
const FAINT: u8 = 24;
const WORD_WIDTH: f64 = 0.06;
/// Letters this close are one word.
const LETTER_GAP: usize = 3;

/// Neighbours in a flat part differ by no more, and the whole part by these levels from its grey.
const SMOOTH: u8 = 3;
const FLAT_LEVELS: usize = 6;

/// Between two shots of footage most of what changes has a colour before and after, and not one
/// colour alone. An interface is grey or flat on at least one side.
const CHANGED: u8 = 24;
const LEAST_CHANGED: f64 = 0.02;
const COLOURED: u8 = 16;
const FOOTAGE_SHARE: f64 = 0.45;
const ONE_COLOUR: f64 = 0.8;

/// Typed letters are strong, few, stand together and stay.
const CONTRAST: u8 = 40;
const INK_SHARE: f64 = 0.0008;
const INK_AREA: f64 = 0.05;
const INK_KEPT: f64 = 0.75;

/// Pixels that hang together, by their outermost places.
struct Mark {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
}

/// Ink that wasn't there before.
struct Ink {
    places: Vec<usize>,
    /// The share of the picture that the box around it takes.
    area: f64,
}

/// What a sample shows. `width` is that of the picture.
pub trait Look {
    /// Whether nearly all of it is like its edges, with a speck or a cursor at most.
    fn is_empty(&self, width: usize) -> bool;
    /// Whether it is a flat ground with nothing but a line or two of tiny words. One without any
    /// words is empty instead.
    fn is_thin(&self, width: usize) -> bool;
    /// Whether letters appeared since `before`. Changes this small are lost in the mean.
    fn has_new_ink(&self, before: &Self, width: usize) -> bool;
    /// Whether something was typed since `before` that is still there in `after`.
    fn is_typed_since(&self, before: &Self, after: &Self, width: usize) -> bool;
}

impl Look for Sample {
    fn is_empty(&self, width: usize) -> bool {
        if width == 0 || self.grey.len() < width {
            return false;
        }
        let ground = ground_of(self, width);
        let is_mark = |grey: &u8| grey.abs_diff(ground) > MARK;
        let count = self.grey.iter().filter(|grey| is_mark(grey)).count();
        if count as f64 > EMPTY_SHARE * self.grey.len() as f64 {
            return false;
        }
        let marks = self.grey.iter().map(is_mark).collect();
        marks_in(marks, width).len() <= EMPTY_MARKS
    }

    fn is_thin(&self, width: usize) -> bool {
        if width == 0 || self.grey.len() < width {
            return false;
        }
        let height = self.grey.len() / width;
        let (level, count) = commonest(&histogram(self.grey.iter()), THIN_LEVELS);
        if (count as f64) < THIN_SHARE * self.grey.len() as f64 {
            return false;
        }
        let mut marks: Vec<_> = self
            .grey
            .iter()
            .map(|grey| grey.abs_diff(level) >= FAINT)
            .collect();
        marks.chunks_exact_mut(width).for_each(join_letters);
        let widest = WORD_WIDTH * width.min(height) as f64;
        let words = marks_in(marks, width);
        let words = words
            .iter()
            .filter(|word| (word.right - word.left + 1) as f64 >= widest);
        let tallest = words.map(|word| word.bottom - word.top + 1).max();
        tallest.is_some_and(|tall| (tall as f64) < THIN_TALL * height as f64)
    }

    fn has_new_ink(&self, before: &Self, width: usize) -> bool {
        ink_between(before, self, width).places.len() as f64 >= INK_SHARE * self.grey.len() as f64
    }

    fn is_typed_since(&self, before: &Self, after: &Self, width: usize) -> bool {
        let ink = ink_between(before, self, width);
        if (ink.places.len() as f64) < INK_SHARE * self.grey.len() as f64 || ink.area > INK_AREA {
            return false;
        }
        let stays = |at: &&usize| before.grey[**at].abs_diff(after.grey[**at]) >= CONTRAST;
        let kept = ink.places.iter().filter(stays).count();
        kept as f64 >= INK_KEPT * ink.places.len() as f64
    }
}

/// The grey that most of its edge has.
fn ground_of(sample: &Sample, width: usize) -> u8 {
    let rows = sample.grey.chunks_exact(width);
    let mut edge: Vec<_> = rows.flat_map(|row| [row[0], row[width - 1]]).collect();
    edge.extend(&sample.grey[..width]);
    edge.extend(&sample.grey[sample.grey.len() - width..]);
    edge.sort_unstable();
    edge[edge.len() / 2]
}

/// The share of it that is one flat colour.
pub fn flat_share(sample: &Sample, width: usize) -> f64 {
    if width < 2 || sample.grey.len() < 2 * width {
        return 0.0;
    }
    let grey = &sample.grey;
    let is_smooth = |at: &usize| {
        let beside = if at % width + 1 < width {
            at + 1
        } else {
            at - 1
        };
        let below = if at + width < grey.len() {
            at + width
        } else {
            at - width
        };
        grey[*at].abs_diff(grey[beside]) <= SMOOTH && grey[*at].abs_diff(grey[below]) <= SMOOTH
    };
    let smooth = (0..grey.len()).filter(is_smooth).map(|at| &grey[at]);
    let (_, count) = commonest(&histogram(smooth), FLAT_LEVELS);
    count as f64 / grey.len() as f64
}

/// The strong changes from one to the other.
fn ink_between(before: &Sample, sample: &Sample, width: usize) -> Ink {
    let pairs = before.grey.iter().zip(&sample.grey).enumerate();
    let changed = pairs.filter(|(_, (a, b))| a.abs_diff(**b) >= CONTRAST);
    let places: Vec<_> = changed.map(|(at, _)| at).collect();
    let columns = || places.iter().map(|at| at % width);
    let across = columns().max().zip(columns().min());
    let down = places.last().zip(places.first());
    let area = across.zip(down).map(|((right, left), (last, first))| {
        (right - left + 1) * (last / width - first / width + 1)
    });
    Ink {
        area: area.unwrap_or(0) as f64 / sample.grey.len().max(1) as f64,
        places,
    }
}

/// Fills the gaps between the letters of a word.
fn join_letters(row: &mut [bool]) {
    let mut last = None;
    for at in 0..row.len() {
        if !row[at] {
            continue;
        }
        if let Some(last) = last.filter(|last| at - last <= LETTER_GAP) {
            row[last..at].fill(true);
        }
        last = Some(at);
    }
}

fn histogram<'a>(greys: impl Iterator<Item = &'a u8>) -> [usize; 256] {
    let mut counts = [0; 256];
    greys.for_each(|grey| counts[usize::from(*grey)] += 1);
    counts
}

/// The grey with the most pixels around it, and how many those are.
fn commonest(counts: &[usize; 256], around: usize) -> (u8, usize) {
    let near = |level: usize| {
        let greys = level.saturating_sub(around)..=(level + around).min(255);
        counts[greys].iter().sum::<usize>()
    };
    let weight = |level: &u8| (near(usize::from(*level)), counts[usize::from(*level)]);
    let best = (0..=255_u8).max_by_key(weight);
    let level = best.unwrap_or_default();
    (level, near(usize::from(level)))
}

/// The groups of pixels that touch each other, corners included.
fn marks_in(mut is_mark: Vec<bool>, width: usize) -> Vec<Mark> {
    let height = is_mark.len() / width;
    let mut marks = Vec::new();
    let mut open = Vec::new();
    for start in 0..is_mark.len() {
        if !std::mem::take(&mut is_mark[start]) {
            continue;
        }
        let mut mark = Mark {
            left: width,
            right: 0,
            top: height,
            bottom: 0,
        };
        open.push(start);
        while let Some(at) = open.pop() {
            let (x, y) = (at % width, at / width);
            mark.left = mark.left.min(x);
            mark.right = mark.right.max(x);
            mark.top = mark.top.min(y);
            mark.bottom = mark.bottom.max(y);
            for row in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for column in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let next = row * width + column;
                    if std::mem::take(&mut is_mark[next]) {
                        open.push(next);
                    }
                }
            }
        }
        marks.push(mark);
    }
    marks
}

/// The mean, from 0 to 1.
pub fn difference(one: &Sample, other: &Sample) -> f64 {
    let pairs = one.grey.iter().zip(&other.grey);
    let sum: u64 = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    sum as f64 / (one.grey.len().max(1) as f64 * 255.0)
}

/// Whether the change from one to the other is one from footage to footage.
pub fn is_between_footage(one: &Sample, other: &Sample) -> bool {
    let greys = one.grey.iter().zip(&other.grey).enumerate();
    let changed = greys.filter(|(_, (a, b))| a.abs_diff(**b) >= CHANGED);
    let changed: Vec<_> = changed.map(|(at, _)| at).collect();
    let is_enough = |count: usize, share: f64| count as f64 >= share * changed.len() as f64;
    let is_footage = |side: &Sample| {
        let coloured = changed.iter().filter(|at| side.colour[**at] >= COLOURED);
        let (_, alike) = commonest(
            &histogram(changed.iter().map(|at| &side.grey[*at])),
            FLAT_LEVELS,
        );
        is_enough(coloured.count(), FOOTAGE_SHARE) && !is_enough(alike, ONE_COLOUR)
    };
    changed.len() as f64 >= LEAST_CHANGED * one.grey.len() as f64
        && is_footage(one)
        && is_footage(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (320, 200);

    /// A ground with bars on it: left, top, width, height.
    fn drawn(ground: u8, bars: &[[usize; 4]]) -> Sample {
        let mut grey = vec![ground; SIZE.0 * SIZE.1];
        for [left, top, width, height] in bars {
            for row in *top..top + height {
                grey[row * SIZE.0 + left..][..*width].fill(220);
            }
        }
        Sample {
            frame: 0,
            colour: vec![0; grey.len()],
            grey,
        }
    }

    #[test]
    fn an_empty_picture_has_a_cursor_at_most_and_a_thin_one_tiny_words() {
        let kind = |bars: &[[usize; 4]]| {
            let picture = drawn(12, bars);
            (picture.is_empty(SIZE.0), picture.is_thin(SIZE.0))
        };
        assert_eq!(kind(&[[100, 90, 4, 6]]), (true, false));
        let letters = |height: usize| [0, 1, 2, 3, 4].map(|at| [60 + at * 6, 90, 4, height]);
        assert_eq!(kind(&letters(4)), (false, true));
        assert_eq!(kind(&letters(12)), (false, false));
    }

    #[test]
    fn a_ground_counts_as_flat_and_footage_does_not() {
        assert!(flat_share(&drawn(12, &[[80, 50, 160, 100]]), SIZE.0) > 0.7);
        let mut busy = drawn(12, &[]);
        for (at, grey) in busy.grey.iter_mut().enumerate() {
            *grey = (at * 37 % 251) as u8;
        }
        assert!(flat_share(&busy, SIZE.0) < 0.1);
    }

    #[test]
    fn typing_stays_and_a_cursor_moves_on() {
        let words = |count: usize| {
            let letters: Vec<_> = (0..count).map(|at| [60 + at * 6, 90, 4, 8]).collect();
            drawn(12, &letters)
        };
        assert!(words(3).is_typed_since(&words(1), &words(5), SIZE.0));
        let cursor = |left: usize| drawn(12, &[[left, 90, 8, 12]]);
        assert!(!cursor(100).is_typed_since(&cursor(60), &cursor(140), SIZE.0));
    }

    #[test]
    fn a_cut_between_footage_has_colours_on_both_sides() {
        let shot = |grey: u8, colour: u8, levels: u8| Sample {
            grey: (0..100).map(|at| grey + at % levels).collect(),
            colour: vec![colour; 100],
            ..Sample::default()
        };
        let sea = shot(40, 60, 30);
        assert!(is_between_footage(&sea, &shot(160, 40, 30)));
        assert!(!is_between_footage(&sea, &shot(160, 4, 30)));
        assert!(!is_between_footage(&sea, &shot(160, 40, 1)));
        assert!(!is_between_footage(&sea, &shot(50, 60, 30)));
    }
}
