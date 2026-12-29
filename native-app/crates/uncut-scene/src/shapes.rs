//! Outlines as geometry: boxes, pieces of a circle, and the part of a line that is drawn.

use std::f64::consts::FRAC_PI_2;

use kurbo::{BezPath, ParamCurve as _, ParamCurveArclen as _, PathEl, Point, Rect, Vec2};

use crate::draw::Geometry;
use crate::node::Sector;

const FULL_TURN: f64 = 360.0;
/// How exactly the length of a curve is measured, in pixels.
const LENGTH_ACCURACY: f64 = 0.05;
/// Pieces of a line that lie closer than this are one.
const JOINED: f64 = 1e-3;

pub(crate) fn box_geometry(area: Rect, radii: [f64; 4]) -> Geometry {
    if radii.iter().all(|radius| *radius <= 0.0) {
        Geometry::Rect(area)
    } else {
        Geometry::Rounded(area, radii)
    }
}

/// The curve alone, or the piece it cuts out of the circle that fills `area`.
pub(crate) fn sector_path(sector: &Sector, area: Rect, is_curve: bool) -> BezPath {
    let circle = Circle {
        center: area.center(),
        stretch: Vec2::new(area.width(), area.height()) / area.width().max(f64::MIN_POSITIVE),
    };
    let outer = area.width() / 2.0;
    let from = sector.from.min(sector.to);
    let sweep = (sector.to - sector.from).abs().min(FULL_TURN);
    let mut path = BezPath::new();
    if sweep <= 0.0 || outer <= 0.0 {
        return path;
    }
    let (start, end) = (from.to_radians(), (from + sweep).to_radians());
    let inner = sector.inner.unwrap_or(0.0).clamp(0.0, outer);
    if is_curve || sweep >= FULL_TURN {
        path.move_to(circle.at(outer, start));
        circle.arc(&mut path, outer, start, end);
        if sweep >= FULL_TURN {
            path.close_path();
        }
        if !is_curve && inner > 0.0 {
            path.move_to(circle.at(inner, end));
            circle.arc(&mut path, inner, end, start);
            path.close_path();
        }
        return path;
    }
    let half = libm::sin((end - start).min(std::f64::consts::PI) / 2.0);
    let radius = sector.radius.min((outer - inner) / 2.0).max(0.0);
    let corner = radius.min(outer * half / (1.0 + half));
    let (lean, along) = corner_of(outer - corner, corner);
    path.move_to(circle.at(along, start));
    circle.corner(&mut path, (outer, start), (outer, start + lean));
    circle.arc(&mut path, outer, start + lean, end - lean);
    circle.corner(&mut path, (outer, end), (along, end));
    if inner <= 0.0 {
        path.line_to(circle.center);
        path.close_path();
        return path;
    }
    let widest = if half < 1.0 {
        inner * half / (1.0 - half)
    } else {
        f64::MAX
    };
    let corner = radius.min(widest);
    let (lean, along) = corner_of(inner + corner, corner);
    path.line_to(circle.at(along, end));
    circle.corner(&mut path, (inner, end), (inner, end - lean));
    circle.arc(&mut path, inner, end - lean, start + lean);
    circle.corner(&mut path, (inner, start), (along, start));
    path.close_path();
    path
}

/// For a round corner whose middle lies this far out: the angle from the straight edge to where it
/// meets the curve, and how far out it meets the edge.
fn corner_of(distance: f64, radius: f64) -> (f64, f64) {
    if radius <= 0.0 || distance <= 0.0 {
        return (0.0, distance);
    }
    let lean = libm::asin((radius / distance).min(1.0));
    let along = libm::sqrt((distance * distance - radius * radius).max(0.0));
    (lean, along)
}

struct Circle {
    center: Point,
    /// An ellipse is a circle that was stretched.
    stretch: Vec2,
}

impl Circle {
    fn point(&self, by: Vec2) -> Point {
        self.center + Vec2::new(by.x * self.stretch.x, by.y * self.stretch.y)
    }

    fn at(&self, radius: f64, angle: f64) -> Point {
        self.point(direction(angle) * radius)
    }

    /// Goes on from where the path is, along the circle.
    fn arc(&self, path: &mut BezPath, radius: f64, from: f64, to: f64) {
        let parts = ((to - from).abs() / FRAC_PI_2).ceil().max(1.0);
        let step = (to - from) / parts;
        let pull = 4.0 / 3.0 * libm::tan(step / 4.0) * radius;
        for part in 0..parts as usize {
            let start = from + step * part as f64;
            let end = start + step;
            path.curve_to(
                self.point(direction(start) * radius + tangent(start) * pull),
                self.point(direction(end) * radius - tangent(end) * pull),
                self.at(radius, end),
            );
        }
    }

    /// Rounds the corner at one place on the way to another, both as a radius and an angle.
    fn corner(&self, path: &mut BezPath, tip: (f64, f64), to: (f64, f64)) {
        const ROUND: f64 = 0.552_284_749_8;
        let Some(PathEl::MoveTo(from) | PathEl::LineTo(from) | PathEl::CurveTo(_, _, from)) =
            path.elements().last().copied()
        else {
            return;
        };
        let (tip, to) = (self.at(tip.0, tip.1), self.at(to.0, to.1));
        if from.distance(to) > JOINED {
            path.curve_to(from.lerp(tip, ROUND), to.lerp(tip, ROUND), to);
        }
    }
}

/// Clockwise from the top.
fn direction(angle: f64) -> Vec2 {
    let (sin, cos) = libm::sincos(angle);
    Vec2::new(sin, -cos)
}

fn tangent(angle: f64) -> Vec2 {
    let (sin, cos) = libm::sincos(angle);
    Vec2::new(cos, sin)
}

/// The part of a line between two shares of its length.
pub(crate) fn trimmed(path: &BezPath, [from, to]: [f64; 2]) -> BezPath {
    let segments: Vec<_> = path
        .segments()
        .map(|segment| (segment, segment.arclen(LENGTH_ACCURACY)))
        .collect();
    let total: f64 = segments.iter().map(|(_, length)| length).sum();
    let (from, to) = (from.max(0.0) * total, to.min(1.0) * total);
    let mut out = BezPath::new();
    let mut pen: Option<Point> = None;
    let mut done = 0.0;
    for (segment, length) in segments {
        let (start, end) = ((from - done).max(0.0), (to - done).min(length));
        done += length;
        if end <= start || length <= 0.0 {
            continue;
        }
        let share = |distance: f64| {
            if distance <= 0.0 {
                0.0
            } else if distance >= length {
                1.0
            } else {
                segment.inv_arclen(distance, LENGTH_ACCURACY)
            }
        };
        let piece = segment.subsegment(share(start)..share(end));
        if pen.is_none_or(|pen| pen.distance(piece.start()) > JOINED) {
            out.move_to(piece.start());
        }
        out.push(piece.as_path_el());
        pen = Some(piece.end());
    }
    out
}

/// Everything within `around` but not in the box, for shadows that stop at the edge of what casts
/// them.
pub(crate) fn outside(area: &Geometry, around: Rect) -> BezPath {
    let mut path = area.to_path().reverse_subpaths();
    path.extend(Geometry::Rect(around).to_path());
    path
}

#[cfg(test)]
mod tests {
    use kurbo::Shape as _;

    use super::*;

    const AREA: Rect = Rect::new(0.0, 0.0, 200.0, 200.0);

    fn sector(inner: Option<f64>, from: f64, to: f64, radius: f64) -> Sector {
        Sector {
            inner,
            from,
            to,
            radius,
        }
    }

    fn area(sector: &Sector) -> f64 {
        sector_path(sector, AREA, false).area().abs()
    }

    #[test]
    fn pieces_have_the_area_of_their_share() {
        let full = std::f64::consts::PI * 100.0 * 100.0;
        assert!((area(&sector(None, 0.0, 90.0, 0.0)) - full / 4.0).abs() < 10.0);
        assert!((area(&sector(Some(50.0), 30.0, 210.0, 0.0)) - full * 0.375).abs() < 10.0);
        assert!((area(&sector(Some(50.0), 0.0, 360.0, 0.0)) - full * 0.75).abs() < 10.0);
        assert_eq!(area(&sector(None, 40.0, 40.0, 0.0)), 0.0);
    }

    #[test]
    fn a_piece_starts_at_the_top_and_goes_clockwise() {
        let bounds = sector_path(&sector(None, 0.0, 90.0, 0.0), AREA, false).bounding_box();
        assert!((bounds.x0 - 100.0).abs() < 0.01 && (bounds.y1 - 100.0).abs() < 0.01);
    }

    #[test]
    fn round_corners_take_a_little_away() {
        let sharp = area(&sector(Some(60.0), 0.0, 120.0, 0.0));
        let round = area(&sector(Some(60.0), 0.0, 120.0, 10.0));
        let lost = 4.0 * (100.0 - 25.0 * std::f64::consts::PI);
        assert!(
            (sharp - round - lost).abs() < 0.15 * lost,
            "{sharp} {round}"
        );
        let narrow = area(&sector(Some(60.0), 0.0, 4.0, 40.0));
        assert!(narrow > 0.0 && narrow < area(&sector(Some(60.0), 0.0, 4.0, 0.0)));
    }

    #[test]
    fn a_trimmed_line_has_the_share_of_its_length() {
        let circle = sector_path(&sector(None, 0.0, 360.0, 0.0), AREA, true);
        let whole = circle.perimeter(0.01);
        let part = trimmed(&circle, [0.25, 0.6]);
        assert!((part.perimeter(0.01) - 0.35 * whole).abs() < 0.2);
        assert!(trimmed(&circle, [0.4, 0.4]).elements().is_empty());
    }
}
