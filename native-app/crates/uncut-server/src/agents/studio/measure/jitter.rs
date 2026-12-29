//! What only frames that follow each other show at their full size: text that shakes by a pixel, and
//! a line of one pixel along an edge.

use std::collections::BTreeMap;

use uncut_agent::hosts::{Shake, Sliver};
use uncut_render::Picture;

/// The parts of the picture that are followed on their own.
const TILE: (usize, usize) = (96, 48);
/// How far up and down they are looked for.
const FARTHEST: usize = 2;
/// A tile with less difference between its rows has nothing to follow.
const LEAST_DETAIL: f64 = 2.0;
/// Below this mean difference a tile hasn't moved.
const STILL: f64 = 0.75;
/// A move has to match this well, or this share of what is there without it.
const MATCH: (f64, f64) = (2.0, 0.25);
/// A shake is back after at most so many frames, and then rests for so many.
const LONGEST_SHAKE: usize = 4;
const REST: usize = 3;
/// How far the outermost line of a sliver is from the next, how alike the next two are, and the
/// share of the edge where that is so.
const STEP: u8 = 20;
const FLAT: u8 = 6;
const EDGE_SHARE: f64 = 0.5;

const EDGES: [&str; 4] = ["left", "right", "top", "bottom"];

/// How far down a tile moved from one frame to the next. None when it changed in another way.
type Step = Option<i32>;

/// Takes frames that follow each other, one at a time.
pub struct Motion {
    width: usize,
    height: usize,
    frames: Vec<i64>,
    last: Vec<u8>,
    tiles: Vec<Tile>,
    /// For each edge, whether each frame has a line along it.
    lined: [Vec<bool>; 4],
}

struct Tile {
    left: usize,
    top: usize,
    steps: Vec<Step>,
}

impl Motion {
    pub fn new((width, height): (u32, u32)) -> Self {
        let (width, height) = (width as usize, height as usize);
        let rows = (height.saturating_sub(2 * FARTHEST)) / TILE.1;
        let tiles = (0..rows).flat_map(|row| {
            (0..width / TILE.0).map(move |column| Tile {
                left: column * TILE.0,
                top: FARTHEST + row * TILE.1,
                steps: Vec::new(),
            })
        });
        Self {
            width,
            height,
            frames: Vec::new(),
            last: Vec::new(),
            tiles: tiles.collect(),
            lined: Default::default(),
        }
    }

    pub fn add(&mut self, frame: i64, picture: &Picture) {
        self.add_grey(frame, grey_of(picture));
    }

    fn add_grey(&mut self, frame: i64, grey: Vec<u8>) {
        if !self.frames.is_empty() {
            for tile in &mut self.tiles {
                let step = tile.step(&self.last, &grey, self.width);
                tile.steps.push(step);
            }
        }
        for (edge, lined) in self.lined.iter_mut().enumerate() {
            lined.push(has_line(&grey, (self.width, self.height), edge));
        }
        self.frames.push(frame);
        self.last = grey;
    }

    pub fn finish(self) -> (Vec<Shake>, Vec<Sliver>) {
        (self.shakes(), self.slivers())
    }

    /// Those of tiles that shake together are one.
    fn shakes(&self) -> Vec<Shake> {
        let mut found: BTreeMap<(i64, i64), Shake> = BTreeMap::new();
        for tile in &self.tiles {
            let mut at = 0;
            while at < tile.steps.len() {
                if let Some(back_at) = back_of(&tile.steps, at) {
                    let (frame, back) = (self.frames[at + 1], self.frames[back_at + 1]);
                    let is_up = tile.steps[at].is_some_and(|step| step < 0);
                    let area = [tile.left, tile.top, TILE.0, TILE.1];
                    let shake = found.entry((frame, back)).or_insert(Shake {
                        frame,
                        back,
                        is_up,
                        area,
                        tiles: 0,
                    });
                    shake.area = around(shake.area, area);
                    shake.tiles += 1;
                    at = back_at;
                }
                at += 1;
            }
        }
        let mut shakes: Vec<_> = found.into_values().collect();
        shakes.sort_by_key(|shake| (shake.frame, std::cmp::Reverse(shake.tiles)));
        shakes
    }

    fn slivers(&self) -> Vec<Sliver> {
        let mut found: Vec<Sliver> = Vec::new();
        for (edge, lined) in EDGES.into_iter().zip(&self.lined) {
            let with_line = self.frames.iter().zip(lined).filter(|(_, lined)| **lined);
            for (frame, _) in with_line {
                match found.last_mut() {
                    Some(last) if last.edge == edge && last.end + 1 == *frame => last.end = *frame,
                    _ => found.push(Sliver {
                        edge,
                        start: *frame,
                        end: *frame,
                    }),
                }
            }
        }
        found.sort_by_key(|sliver| sliver.start);
        found
    }
}

fn around(one: [usize; 4], other: [usize; 4]) -> [usize; 4] {
    let left = one[0].min(other[0]);
    let top = one[1].min(other[1]);
    let right = (one[0] + one[2]).max(other[0] + other[2]);
    let bottom = (one[1] + one[3]).max(other[1] + other[3]);
    [left, top, right - left, bottom - top]
}

pub fn grey_of(picture: &Picture) -> Vec<u8> {
    let (pixels, _) = picture.rgba.as_chunks::<4>();
    let grey = |[r, g, b, _]: &[u8; 4]| {
        let sum = 299 * u32::from(*r) + 587 * u32::from(*g) + 114 * u32::from(*b);
        ((sum + 500) / 1000) as u8
    };
    pixels.iter().map(grey).collect()
}

impl Tile {
    fn step(&self, before: &[u8], now: &[u8], width: usize) -> Step {
        let shift = |by: i32| self.difference(before, now, width, by);
        let still = shift(0);
        if still < STILL {
            return Some(0);
        }
        if self.detail(before, width) < LEAST_DETAIL {
            return None;
        }
        let farthest = FARTHEST as i32;
        let moves = (-farthest..=farthest).filter(|by| *by != 0);
        let (best, difference) = moves.fold((0, still), |best, by| {
            let difference = shift(by);
            if difference < best.1 {
                (by, difference)
            } else {
                best
            }
        });
        let is_match = difference <= MATCH.0.max(MATCH.1 * still);
        (best != 0 && is_match).then_some(best)
    }

    fn rows(&self) -> std::ops::Range<usize> {
        self.top..self.top + TILE.1
    }

    fn row<'a>(&self, grey: &'a [u8], width: usize, y: usize) -> &'a [u8] {
        let start = y * width + self.left;
        &grey[start..start + TILE.0]
    }

    /// The mean between the tile and the one that lies `by` lower in the next frame.
    fn difference(&self, before: &[u8], now: &[u8], width: usize, by: i32) -> f64 {
        let sum: u32 = self
            .rows()
            .map(|y| {
                let moved = y.saturating_add_signed(by as isize);
                apart(self.row(before, width, y), self.row(now, width, moved))
            })
            .sum();
        f64::from(sum) / (TILE.0 * TILE.1) as f64
    }

    fn detail(&self, grey: &[u8], width: usize) -> f64 {
        let rows = self.rows().take(TILE.1 - 1);
        let sum: u32 = rows
            .map(|y| apart(self.row(grey, width, y), self.row(grey, width, y + 1)))
            .sum();
        f64::from(sum) / (TILE.0 * (TILE.1 - 1)) as f64
    }
}

fn apart(one: &[u8], other: &[u8]) -> u32 {
    let pairs = one.iter().zip(other);
    pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum()
}

/// The step that brings a tile back which moved by a pixel in the step `at`, when it then doesn't
/// carry on that way.
fn back_of(steps: &[Step], at: usize) -> Option<usize> {
    let first = steps[at].filter(|step| step.abs() == 1)?;
    let last = (at + LONGEST_SHAKE).min(steps.len() - 1);
    let next = (at + 1..=last).find(|index| steps[*index] != Some(0))?;
    if steps[next] != Some(-first) {
        return None;
    }
    let after = steps.get(next + 1..next + 1 + REST)?;
    let carries_on = |step: &Step| step.is_none_or(|step| step.signum() == -first);
    (!after.iter().any(carries_on)).then_some(next)
}

fn has_line(grey: &[u8], (width, height): (usize, usize), edge: usize) -> bool {
    if width < 3 || height < 3 {
        return false;
    }
    let pixel = |depth: usize, along: usize| match edge {
        0 => grey[along * width + depth],
        1 => grey[along * width + width - 1 - depth],
        2 => grey[depth * width + along],
        _ => grey[(height - 1 - depth) * width + along],
    };
    let length = if edge < 2 { height } else { width };
    let is_lined = |along: &usize| {
        let [outer, inner, deeper] = [0, 1, 2].map(|depth| pixel(depth, *along));
        outer.abs_diff(inner) >= STEP && inner.abs_diff(deeper) <= FLAT
    };
    let lined = (0..length).filter(is_lined).count();
    lined as f64 >= EDGE_SHARE * length as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (192, 100);

    /// Stripes across the picture, moved down.
    fn stripes(by: usize) -> Vec<u8> {
        let row = |y: usize| {
            if ((y + 40 - by) / 5).is_multiple_of(2) {
                30
            } else {
                220
            }
        };
        (0..SIZE.1).flat_map(|y| [row(y); SIZE.0]).collect()
    }

    fn motion(frames: impl IntoIterator<Item = Vec<u8>>) -> (Vec<Shake>, Vec<Sliver>) {
        let mut motion = Motion::new((SIZE.0 as u32, SIZE.1 as u32));
        for (frame, grey) in (10..).zip(frames) {
            motion.add_grey(frame, grey);
        }
        motion.finish()
    }

    fn shakes(moves: &[usize]) -> Vec<Shake> {
        motion(moves.iter().map(|by| stripes(*by))).0
    }

    #[test]
    fn a_pixel_there_and_back_is_a_shake() {
        let found = shakes(&[2, 2, 3, 2, 2, 2, 2]);
        let whole = Shake {
            frame: 12,
            back: 13,
            is_up: false,
            area: [0, 2, 192, 96],
            tiles: 4,
        };
        assert_eq!(found, [whole]);
        assert!(shakes(&[3, 3, 2, 3, 3, 3, 3])[0].is_up);
    }

    #[test]
    fn a_move_a_float_and_a_jump_are_none() {
        for calm in [
            [2, 2, 2, 2, 2, 2, 2],
            [0, 1, 2, 3, 4, 5, 6],
            [2, 3, 2, 1, 0, 0, 0],
            [2, 4, 2, 2, 2, 2, 2],
            [2, 2, 2, 2, 2, 3, 2],
        ] {
            assert_eq!(shakes(&calm), [], "{calm:?}");
        }
    }

    #[test]
    fn a_line_along_an_edge_is_told_with_its_frames() {
        let flat = vec![200; SIZE.0 * SIZE.1];
        let mut lined = flat.clone();
        (0..SIZE.1).for_each(|y| lined[y * SIZE.0] = 90);
        let frames = [flat.clone(), lined.clone(), lined.clone(), flat, lined];
        let left = |start, end| Sliver {
            edge: "left",
            start,
            end,
        };
        assert_eq!(motion(frames).1, [left(11, 12), left(14, 14)]);
    }
}
