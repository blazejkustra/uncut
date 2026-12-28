//! The box of an item on the canvas, and what a pull at one of its handles makes of it.

use uncut_core::clip_box::Rect;
use uncut_engine::Outline;

pub type Point = (f64, f64);

/// Canvas pixels that a side keeps at least.
const LEAST_SIDE: f64 = 16.0;
/// Degrees around an upright or level box in which it stays that.
const LEVEL: f64 = 3.0;
const STEP: f64 = 15.0;

/// A box turned about its middle, in canvas pixels and degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub area: Rect,
    pub turn: f64,
}

/// Where a box is held: -1 is its left or upper side, 1 the right or lower one, 0 the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grip(pub i8, pub i8);

impl Grip {
    pub const ALL: [Self; 8] = [
        Self(-1, -1),
        Self(1, -1),
        Self(1, 1),
        Self(-1, 1),
        Self(-1, 0),
        Self(1, 0),
        Self(0, -1),
        Self(0, 1),
    ];

    pub fn is_corner(self) -> bool {
        self.0 != 0 && self.1 != 0
    }

    fn opposite(self) -> Self {
        Self(-self.0, -self.1)
    }
}

/// How a pull changes a box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Manner {
    pub is_free: bool,
    pub from_middle: bool,
}

pub fn turned((x, y): Point, degrees: f64) -> Point {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

impl From<&Outline> for Shape {
    fn from(outline: &Outline) -> Self {
        Self {
            area: outline.area,
            turn: outline.turn,
        }
    }
}

impl Shape {
    pub fn middle(&self) -> Point {
        let Rect { x, y, w, h } = self.area;
        (x + w / 2.0, y + h / 2.0)
    }

    /// Where a handle is on the canvas.
    pub fn at(&self, grip: Grip) -> Point {
        let (x, y) = self.middle();
        let across = f64::from(grip.0) * self.area.w / 2.0;
        let down = f64::from(grip.1) * self.area.h / 2.0;
        let (across, down) = turned((across, down), self.turn);
        (x + across, y + down)
    }

    pub fn corners(&self) -> [Point; 4] {
        [Grip(-1, -1), Grip(1, -1), Grip(1, 1), Grip(-1, 1)].map(|grip| self.at(grip))
    }

    pub fn holds(&self, (x, y): Point) -> bool {
        let middle = self.middle();
        let (across, down) = turned((x - middle.0, y - middle.1), -self.turn);
        across.abs() <= self.area.w / 2.0 && down.abs() <= self.area.h / 2.0
    }

    /// The side or the corner that goes through a point, or right beside it.
    pub fn edge_at(&self, at: Point, reach: f64) -> Option<Grip> {
        let (across, down) = self.within(at);
        let side = |at: f64, length: f64| {
            let inside = reach.min(length / 4.0);
            match () {
                () if at < -reach || at > length + reach => None,
                () if at <= inside => Some(-1),
                () if at >= length - inside => Some(1),
                () => Some(0),
            }
        };
        let grip = Grip(side(across, self.area.w)?, side(down, self.area.h)?);
        (grip != Grip(0, 0)).then_some(grip)
    }

    /// A point of the canvas, counted from the corner of the box along its sides.
    pub fn within(&self, (x, y): Point) -> Point {
        let middle = self.middle();
        let (across, down) = turned((x - middle.0, y - middle.1), -self.turn);
        (across + self.area.w / 2.0, down + self.area.h / 2.0)
    }

    /// The other way round.
    pub fn outside(&self, (x, y): Point) -> Point {
        let middle = self.middle();
        let from_middle = (x - self.area.w / 2.0, y - self.area.h / 2.0);
        let (across, down) = turned(from_middle, self.turn);
        (middle.0 + across, middle.1 + down)
    }

    /// The upright box around it.
    pub fn bounds(&self) -> Rect {
        let corners = self.corners();
        let ends = |of: fn(&Point) -> f64| {
            let values = corners.iter().map(of);
            values.fold((f64::MAX, f64::MIN), |(least, most), value| {
                (least.min(value), most.max(value))
            })
        };
        let (left, right) = ends(|corner| corner.0);
        let (top, bottom) = ends(|corner| corner.1);
        Rect {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    }

    pub fn moved(&self, (across, down): Point) -> Self {
        Self {
            area: Rect {
                x: self.area.x + across,
                y: self.area.y + down,
                ..self.area
            },
            ..*self
        }
    }

    /// The same box at another size, with one point of it staying where it is.
    pub fn sized(&self, (w, h): Point, fixed: Grip) -> Self {
        let (x, y) = self.at(fixed);
        let across = f64::from(fixed.0) * w / 2.0;
        let down = f64::from(fixed.1) * h / 2.0;
        let (across, down) = turned((across, down), self.turn);
        let area = Rect {
            x: x - across - w / 2.0,
            y: y - down - h / 2.0,
            w,
            h,
        };
        Self { area, ..*self }
    }

    /// The point that a pull leaves where it is.
    pub fn fixed(grip: Grip, manner: Manner) -> Grip {
        if manner.from_middle {
            Grip(0, 0)
        } else {
            grip.opposite()
        }
    }

    /// Pulled at a handle by a way on the canvas. A corner keeps the shape unless the pull is free.
    pub fn pulled(&self, grip: Grip, by: Point, manner: Manner) -> Self {
        let (across, down) = turned(by, -self.turn);
        let both = if manner.from_middle { 2.0 } else { 1.0 };
        let (w, h) = (self.area.w, self.area.h);
        let grown = (
            w + both * f64::from(grip.0) * across,
            h + both * f64::from(grip.1) * down,
        );
        let size = if grip.is_corner() && !manner.is_free {
            let along = (grown.0 * w + grown.1 * h) / (w * w + h * h);
            self.scaled(along)
        } else {
            let least = |side: f64, now: f64| side.max(LEAST_SIDE.min(now));
            (least(grown.0, w), least(grown.1, h))
        };
        self.sized(size, Self::fixed(grip, manner))
    }

    /// Its sides so many times as long, neither too short.
    pub fn scaled(&self, by: f64) -> Point {
        let (w, h) = (self.area.w, self.area.h);
        let least = (LEAST_SIDE / w.min(h).max(f64::EPSILON)).min(1.0);
        (w * by.max(least), h * by.max(least))
    }

    /// Turned by the way from one point to another around the middle.
    pub fn turned_from(&self, from: Point, to: Point, in_steps: bool) -> Self {
        let middle = self.middle();
        let angle = |at: Point| (at.1 - middle.1).atan2(at.0 - middle.0).to_degrees();
        let turn = self.turn + angle(to) - angle(from);
        let turn = if in_steps {
            (turn / STEP).round() * STEP
        } else {
            let level = (turn / 90.0).round() * 90.0;
            if (turn - level).abs() < LEVEL {
                level
            } else {
                turn.round()
            }
        };
        Self {
            turn: within_half_a_turn(turn),
            ..*self
        }
    }
}

fn within_half_a_turn(degrees: f64) -> f64 {
    let turn = degrees.rem_euclid(360.0);
    if turn > 180.0 { turn - 360.0 } else { turn }
}

/// The upright box around several.
pub fn around(shapes: impl Iterator<Item = Shape>) -> Option<Rect> {
    let boxes = shapes.map(|shape| shape.bounds());
    boxes.reduce(|all, one| {
        let (x, y) = (all.x.min(one.x), all.y.min(one.y));
        Rect {
            x,
            y,
            w: (all.x + all.w).max(one.x + one.w) - x,
            h: (all.y + all.h).max(one.y + one.h) - y,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(turn: f64) -> Shape {
        let area = Rect {
            x: 100.0,
            y: 50.0,
            w: 200.0,
            h: 100.0,
        };
        Shape { area, turn }
    }

    fn is_near(one: Point, other: Point) -> bool {
        (one.0 - other.0).abs() < 1e-9 && (one.1 - other.1).abs() < 1e-9
    }

    #[test]
    fn a_pull_leaves_the_opposite_point_where_it_is_however_the_box_is_turned() {
        for turn in [0.0, 30.0, -120.0] {
            for grip in Grip::ALL {
                let before = shape(turn);
                let after = before.pulled(grip, (17.0, 31.0), Manner::default());
                assert!(is_near(
                    before.at(grip.opposite()),
                    after.at(grip.opposite())
                ));
            }
        }
    }

    #[test]
    fn a_corner_keeps_the_shape_unless_the_pull_is_free() {
        let kept = shape(0.0).pulled(Grip(1, 1), (100.0, 50.0), Manner::default());
        assert_eq!((kept.area.w, kept.area.h), (300.0, 150.0));
        let free = Manner {
            is_free: true,
            ..Manner::default()
        };
        let free = shape(0.0).pulled(Grip(1, 1), (100.0, 0.0), free);
        assert_eq!((free.area.w, free.area.h), (300.0, 100.0));
        let least = shape(0.0).pulled(Grip(1, 1), (-900.0, -900.0), Manner::default());
        assert_eq!((least.area.w, least.area.h), (32.0, 16.0));
    }

    #[test]
    fn a_turn_stays_level_near_a_right_angle() {
        let (from, right) = ((200.0, 0.0), (300.0, 103.0));
        assert_eq!(shape(0.0).turned_from(from, right, false).turn, 90.0);
        let half = shape(0.0).turned_from(from, (270.0, 30.0), false);
        assert_eq!(half.turn, 45.0);
        assert!(half.holds((200.0, 100.0)) && !half.holds((290.0, 100.0)));
    }
}
