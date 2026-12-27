//! Motion blur: the moments of an open shutter, and how many of them a frame needs.

use std::sync::Arc;

use kurbo::{Affine, Point, Rect};

use crate::draw::{Command, DrawList, Layer, corners_of};
use crate::resolve::scale_of;

/// How long the shutter is open, and the pictures averaged over that time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shutter {
    samples: u16,
    /// 360 is the whole interval between two frames.
    degrees: f64,
}

const SAMPLES: (f64, f64) = (2.0, 16.0);
const DEGREES: (f64, f64) = (1.0, 360.0);
/// The most sub-frames of a fast frame.
const FINEST: u16 = 32;
/// What moves further than this from one sub-frame to the next shows as copies, in canvas pixels.
const FAR: f64 = 4.0;

impl Default for Shutter {
    fn default() -> Self {
        Self {
            samples: 4,
            degrees: 90.0,
        }
    }
}

impl Shutter {
    /// As a project stores it. What it leaves out is the default.
    pub fn of(samples: Option<f64>, degrees: Option<f64>) -> Self {
        let usual = Self::default();
        let known = |value: Option<f64>| value.filter(|value| value.is_finite());
        Self {
            samples: known(samples).map_or(usual.samples, |samples| {
                (samples + 0.5).floor().clamp(SAMPLES.0, SAMPLES.1) as u16
            }),
            degrees: known(degrees)
                .map_or(usual.degrees, |degrees| degrees.clamp(DEGREES.0, DEGREES.1)),
        }
    }

    /// Frames from the item's start, each in the middle of an equal slot of the open shutter.
    pub fn moments(self, frame: f64, samples: u16) -> impl Iterator<Item = f64> {
        let slot = self.degrees / 360.0 / f64::from(samples.max(1));
        (0..samples).map(move |sample| frame + (f64::from(sample) + 0.5) * slot)
    }

    /// The pictures of a frame: one when nothing moves, more than usual when things move so fast that
    /// they would show as copies. `most` caps that on a slow adapter.
    pub fn open<E>(
        self,
        frame: f64,
        most: u16,
        draw: &mut dyn FnMut(f64) -> Result<Arc<DrawList>, E>,
    ) -> Result<Vec<Arc<DrawList>>, E> {
        let most = most.min(FINEST);
        let mut samples = self.samples;
        let mut lists = self.drawn(frame, samples, draw)?;
        if lists.windows(2).all(|two| two[0].digest == two[1].digest) {
            lists.truncate(1);
            return Ok(lists);
        }
        let mut finer = samples.saturating_mul(4).min(most);
        while finer > samples && is_moving(&lists) {
            samples = finer;
            lists = self.drawn(frame, samples, draw)?;
            finer = samples.saturating_mul(2).min(most);
        }
        Ok(lists)
    }

    fn drawn<E>(
        self,
        frame: f64,
        samples: u16,
        draw: &mut dyn FnMut(f64) -> Result<Arc<DrawList>, E>,
    ) -> Result<Vec<Arc<DrawList>>, E> {
        self.moments(frame, samples).map(draw).collect()
    }
}

/// Most steps are far. Something that jumps once stays in one step however fine they are.
fn is_moving(lists: &[Arc<DrawList>]) -> bool {
    let steps = lists.windows(2);
    let count = steps.len();
    let far = steps.filter(|two| step(&two[0].commands, &two[1].commands) > FAR);
    far.count() * 2 > count
}

/// The longest way of any corner between two drawings of the same things.
fn step(from: &[Command], to: &[Command]) -> f64 {
    let pairs = from.iter().zip(to);
    pairs.map(|(from, to)| moved(from, to)).fold(0.0, f64::max)
}

fn moved(from: &Command, to: &Command) -> f64 {
    if std::mem::discriminant(from) != std::mem::discriminant(to) {
        return 0.0;
    }
    match (from, to) {
        (Command::Layer(from), Command::Layer(to)) => layer_moved(from, to),
        (
            Command::Pieces { pieces, place, .. },
            Command::Pieces {
                pieces: others,
                place: other,
                ..
            },
        ) => {
            let way = |(one, two): (&crate::Piece, &crate::Piece)| {
                (*place * one.place * Point::ZERO).distance(*other * two.place * Point::ZERO)
            };
            pieces.iter().zip(&**others).map(way).fold(0.0, f64::max)
        }
        (
            Command::Space {
                space, size, place, ..
            },
            Command::Space { space: other, .. },
        ) => space.moved(other, *size) * scale_of(*place),
        _ => match (corners(from), corners(to)) {
            (Some(from), Some(to)) => way_between(from, to),
            _ => 0.0,
        },
    }
}

fn layer_moved(from: &Layer, to: &Layer) -> f64 {
    let (Some(first), Some(second)) = (from.tilt, to.tilt) else {
        return step(&from.commands, &to.commands);
    };
    let (Some(one), Some(two)) = (from.flat_bounds(), to.flat_bounds()) else {
        return 0.0;
    };
    let ends = corners_of(one).into_iter().zip(corners_of(two));
    let ways = ends.filter_map(|(one, two)| Some(first.apply(one)?.distance(second.apply(two)?)));
    ways.fold(0.0, f64::max)
}

fn way_between(from: [Point; 4], to: [Point; 4]) -> f64 {
    let ways = from.into_iter().zip(to).map(|(one, two)| one.distance(two));
    ways.fold(0.0, f64::max)
}

/// Where the box of a command lies. Unlike the box around it, this also follows a turn.
fn corners(command: &Command) -> Option<[Point; 4]> {
    let (own, place): (Rect, &Affine) = match command {
        Command::Fill {
            geometry, place, ..
        }
        | Command::Stroke {
            geometry, place, ..
        }
        | Command::Clip { geometry, place } => (geometry.bounds(), place),
        Command::Soft { rect, place, .. } | Command::Picture { rect, place, .. } => (*rect, place),
        Command::Letters { letters, place, .. } => (letters.laid.runs[letters.run].ink?, place),
        Command::Drawing { drawing, place, .. } => {
            let [width, height] = drawing.size();
            (Rect::new(0.0, 0.0, width, height), place)
        }
        Command::Shader { size, place, .. } => (Rect::new(0.0, 0.0, size[0], size[1]), place),
        Command::Pieces { .. } | Command::Space { .. } | Command::Unclip | Command::Layer(_) => {
            return None;
        }
    };
    Some(corners_of(own).map(|corner| *place * corner))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{Color, Fill, Node, Shape};
    use crate::{Fonts, Resolver};

    /// A square that has moved this far at a frame.
    fn square_at(place: impl Fn(f64) -> f64) -> impl FnMut(f64) -> Result<Arc<DrawList>, String> {
        let mut resolver = Resolver::new(Fonts::load(&[]));
        move |frame| {
            let shape = Shape::rounded(0.0).filled(Fill::Solid(Color([1.0; 4])));
            let node = Node::shape(shape).at(place(frame), 0.0, 50.0, 50.0);
            let list = resolver.resolve(&[node], (1920, 1080));
            list.map_err(|error| error.to_string())
        }
    }

    fn count(most: u16, place: impl Fn(f64) -> f64) -> usize {
        let lists = Shutter::default().open(10.0, most, &mut square_at(place));
        lists.expect("a square").len()
    }

    #[test]
    fn the_moments_lie_in_the_middle_of_equal_slots() {
        let moments: Vec<f64> = Shutter::default().moments(10.0, 4).collect();
        assert_eq!(moments, [10.03125, 10.09375, 10.15625, 10.21875]);
        let whole = Shutter::of(Some(2.4), Some(720.0));
        assert_eq!(
            whole.moments(0.0, whole.samples).collect::<Vec<_>>(),
            [0.25, 0.75]
        );
        assert_eq!(Shutter::of(None, Some(f64::NAN)), Shutter::default());
        assert_eq!(Shutter::of(Some(99.0), None).samples, 16);
    }

    #[test]
    fn a_fast_frame_gets_more_pictures_and_a_still_one_a_single_one() {
        assert_eq!(count(32, |_| 100.0), 1);
        assert_eq!(count(32, |frame| 40.0 * frame), 4);
        assert_eq!(count(32, |frame| 200.0 * frame), 16);
        assert_eq!(count(32, |frame| 900.0 * frame), 32);
        assert_eq!(count(4, |frame| 900.0 * frame), 4);
    }

    #[test]
    fn a_single_jump_is_not_drawn_finer() {
        assert_eq!(count(32, |frame| if frame < 10.1 { 0.0 } else { 800.0 }), 4);
    }
}
