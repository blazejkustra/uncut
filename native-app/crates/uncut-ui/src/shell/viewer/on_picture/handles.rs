//! Where the handles of a box are in the window, which one is near a point, and how they are drawn.

use gpui::{Bounds, CursorStyle, PathBuilder, Pixels, Point, Rgba, Window, fill, point, px, size};

use super::pull::Pull;
use super::shape::{Grip, Shape};
use super::snap::Guide;
use crate::host::Rect;
use crate::theme;

/// Points around a handle that belong to it.
pub const NEAR: f64 = 9.0;
/// From the edge of the box to the handle that turns it.
const TURN_AWAY: f64 = 26.0;
/// Points of a side that has room for a handle in its middle.
const ROOM_FOR_SIDE: f64 = 44.0;
const CORNER: f32 = 9.0;
const SIDE: f32 = 7.0;
const TURN: f32 = 18.0;

/// Where the canvas is in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sight {
    pub picture: Rect,
    /// Points per canvas pixel.
    pub scale: f64,
}

/// What a box offers to hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Offers {
    /// Its corners and all sides, and to be turned.
    Everything,
    /// A text's corners and the width of its lines.
    Text,
    /// Its corners and all sides.
    Crop,
    Nothing,
}

impl Sight {
    pub fn on_canvas(&self, at: Point<Pixels>) -> (f64, f64) {
        (
            (f64::from(at.x) - self.picture.x) / self.scale,
            (f64::from(at.y) - self.picture.y) / self.scale,
        )
    }

    pub fn in_window(&self, (x, y): (f64, f64)) -> Point<Pixels> {
        point(
            px((self.picture.x + x * self.scale) as f32),
            px((self.picture.y + y * self.scale) as f32),
        )
    }

    /// The handles of a box with their places in the window.
    pub fn handles(
        &self,
        shape: &Shape,
        offers: Offers,
        viewer: Bounds<Pixels>,
    ) -> Vec<(Pull, Point<Pixels>)> {
        if offers == Offers::Nothing {
            return Vec::new();
        }
        let has_room = |side: f64| side * self.scale >= ROOM_FOR_SIDE;
        let shows = |grip: &Grip| match (grip.is_corner(), grip.0 == 0) {
            (true, _) => true,
            (_, true) => offers != Offers::Text && has_room(shape.area.w),
            (_, false) => offers == Offers::Text || has_room(shape.area.h),
        };
        let grips = Grip::ALL.into_iter().filter(shows);
        let mut all: Vec<_> = grips
            .map(|grip| (Pull::Size(grip), self.in_window(shape.at(grip))))
            .collect();
        if offers != Offers::Crop {
            all.push((Pull::Turn, self.turn_handle(shape, viewer)));
        }
        all
    }

    /// Under the box, over it where there is no room, else inside.
    fn turn_handle(&self, shape: &Shape, viewer: Bounds<Pixels>) -> Point<Pixels> {
        let beyond = |side: f64, away: f64| {
            let taller = Shape {
                area: uncut_core::clip_box::Rect {
                    y: shape.area.y - away / self.scale,
                    h: shape.area.h + 2.0 * away / self.scale,
                    ..shape.area
                },
                ..*shape
            };
            self.in_window(taller.at(Grip(0, side as i8)))
        };
        let places = [(1.0, TURN_AWAY), (-1.0, TURN_AWAY), (1.0, -TURN_AWAY)];
        let places = places.map(|(side, away)| beyond(side, away));
        let seen = viewer.inset(px(TURN / 2.0));
        let is_seen = |at: &&Point<Pixels>| seen.contains(at);
        *places.iter().find(is_seen).unwrap_or(&places[2])
    }
}

pub fn near(handles: &[(Pull, Point<Pixels>)], at: Point<Pixels>) -> Option<Pull> {
    let away = |place: &Point<Pixels>| {
        let (x, y) = (f64::from(place.x - at.x), f64::from(place.y - at.y));
        x.hypot(y)
    };
    let reached = handles.iter().filter(|(_, place)| away(place) <= NEAR);
    let nearest = reached.min_by(|one, other| away(&one.1).total_cmp(&away(&other.1)));
    nearest.map(|(pull, _)| *pull)
}

/// The arrow of a handle points the way the handle goes, also in a box that is turned.
pub fn cursor_of(pull: Pull, turn: f64) -> CursorStyle {
    let Pull::Size(grip) = pull else {
        return CursorStyle::Crosshair;
    };
    let along = f64::from(grip.1).atan2(f64::from(grip.0)).to_degrees() + turn;
    match (along.rem_euclid(180.0) / 45.0).round() as i32 {
        1 => CursorStyle::ResizeUpLeftDownRight,
        2 => CursorStyle::ResizeUpDown,
        3 => CursorStyle::ResizeUpRightDownLeft,
        _ => CursorStyle::ResizeLeftRight,
    }
}

fn paint_line(points: &[Point<Pixels>], width: f32, colour: Rgba, window: &mut Window) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(*first);
    for next in rest {
        path.line_to(*next);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

pub fn paint_box(sight: &Sight, shape: &Shape, colour: Rgba, width: f32, window: &mut Window) {
    let mut corners = shape.corners().map(|at| sight.in_window(at)).to_vec();
    corners.extend_from_within(..2);
    paint_line(&corners, width + 1.5, theme::faded(0x000000, 0.35), window);
    paint_line(&corners, width, colour, window);
}

/// Fills areas of a box, counted from its corner along its sides. One inside another is a hole.
pub fn paint_areas(
    sight: &Sight,
    shape: &Shape,
    areas: &[uncut_core::clip_box::Rect],
    colour: Rgba,
    window: &mut Window,
) {
    let mut path = PathBuilder::fill();
    for area in areas {
        let (right, bottom) = (area.x + area.w, area.y + area.h);
        let corners = [
            (area.x, area.y),
            (right, area.y),
            (right, bottom),
            (area.x, bottom),
        ];
        let [first, rest @ ..] = corners.map(|at| sight.in_window(shape.outside(at)));
        path.move_to(first);
        for next in rest {
            path.line_to(next);
        }
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

pub fn paint_handles(handles: &[(Pull, Point<Pixels>)], window: &mut Window) {
    for (pull, at) in handles {
        match pull {
            Pull::Size(grip) if grip.is_corner() => paint_dot(*at, CORNER, window),
            Pull::Size(_) => paint_dot(*at, SIDE, window),
            Pull::Turn => paint_turn(*at, window),
            Pull::Move => {}
        }
    }
}

fn paint_dot(at: Point<Pixels>, wide: f32, window: &mut Window) {
    let around = Bounds::centered_at(at, size(px(wide + 3.0), px(wide + 3.0)));
    let dot = Bounds::centered_at(at, size(px(wide), px(wide)));
    window.paint_quad(fill(around, theme::ACCENT).corner_radii(px(wide)));
    window.paint_quad(fill(dot, theme::WHITE).corner_radii(px(wide)));
}

/// A round arrow.
fn paint_turn(at: Point<Pixels>, window: &mut Window) {
    let plate = Bounds::centered_at(at, size(px(TURN), px(TURN)));
    window.paint_quad(fill(plate, theme::WHITE).corner_radii(px(TURN)));
    let radius = 4.5_f32;
    let on_ring = |degrees: f32, radius: f32| {
        let angle = degrees.to_radians();
        at + point(px(angle.cos() * radius), px(angle.sin() * radius))
    };
    let ring: Vec<_> = (0..=14)
        .map(|step| on_ring(-30.0 + 20.0 * step as f32, radius))
        .collect();
    paint_line(&ring, 1.5, theme::BLACK, window);
    let tip = [
        on_ring(-30.0, radius - 3.0),
        on_ring(-42.0, radius + 0.4),
        on_ring(-10.0, radius + 2.8),
    ];
    let mut arrow = PathBuilder::fill();
    arrow.move_to(tip[0]);
    arrow.line_to(tip[1]);
    arrow.line_to(tip[2]);
    arrow.close();
    if let Ok(arrow) = arrow.build() {
        window.paint_path(arrow, theme::BLACK);
    }
}

pub fn paint_guide(sight: &Sight, guide: Guide, colour: Rgba, window: &mut Window) {
    let Rect { x, y, w, h } = sight.picture;
    let line = match guide {
        Guide::Upright(at) => Bounds::new(
            point(
                (sight.in_window((at, 0.0)).x - px(0.5)).round(),
                px(y as f32),
            ),
            size(px(1.0), px(h as f32)),
        ),
        Guide::Level(at) => Bounds::new(
            point(
                px(x as f32),
                (sight.in_window((0.0, at)).y - px(0.5)).round(),
            ),
            size(px(w as f32), px(1.0)),
        ),
    };
    window.paint_quad(fill(line, colour));
}

/// Lines at the thirds, and the edge that titles keep free.
pub fn paint_thirds(sight: &Sight, canvas: (f64, f64), margin: f64, window: &mut Window) {
    let thin = theme::faded(0xffffff, 0.28);
    for part in [1.0 / 3.0, 2.0 / 3.0] {
        paint_guide(sight, Guide::Upright(canvas.0 * part), thin, window);
        paint_guide(sight, Guide::Level(canvas.1 * part), thin, window);
    }
    let area = uncut_core::clip_box::Rect {
        x: margin,
        y: margin,
        w: canvas.0 - 2.0 * margin,
        h: canvas.1 - 2.0 * margin,
    };
    let edge = Shape { area, turn: 0.0 };
    let corners = edge.corners().map(|at| sight.in_window(at)).to_vec();
    let round = [&corners[..], &corners[..1]].concat();
    paint_line(&round, 1.0, theme::faded(0xffffff, 0.45), window);
}
