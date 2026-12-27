//! A globe of dots with arcs between places.

use std::f64::consts::PI;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Ellipse, Rect, Shape as _};

use crate::draw::{CURVE_TOLERANCE, Command, Geometry, Paint, Piece, StrokeLine};
use crate::node::{Cap, Color, Fill};

/// One bit for each half degree, from the north down and from 180° west on. Made from the land of
/// Natural Earth at 1:110m, which is in the public domain.
const LAND: &[u8; 32_400] = include_bytes!("land.bits");
const COLUMNS: usize = 720;
const ROWS: usize = 360;

/// Of a dot facing the viewer when there are 6000, as a share of the radius.
const DOT: f64 = 0.0095;
const USUAL_DOTS: f64 = 6000.0;
const ARC_STEPS: usize = 96;
const ARRIVED: f64 = 0.98;

#[derive(Clone, Debug, PartialEq)]
pub struct Globe {
    pub radius: f64,
    /// The longitude that faces the viewer, in degrees.
    pub rotation: f64,
    /// How far the north leans towards the viewer, in degrees.
    pub tilt: f64,
    /// Spread evenly over land and sea. Those on land are drawn.
    pub dots: usize,
    pub dot: Color,
    pub sphere: Color,
    pub rim: Color,
    pub arcs: Vec<GlobeArc>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobeArc {
    /// Latitude and longitude.
    pub from: [f64; 2],
    pub to: [f64; 2],
    /// How much of it is there. Nothing at all at 0.
    pub progress: f64,
    pub color: Color,
    pub width: f64,
    /// How high it rises between places on opposite sides, as a share of the radius.
    pub height: f64,
}

/// Where a place is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobePoint {
    /// From the middle of the globe, with y down.
    pub x: f64,
    pub y: f64,
    /// 1 when it faces the viewer, 0 at the rim, below 0 behind.
    pub front: f64,
}

/// How a globe is turned.
#[derive(Clone, Copy, Debug)]
pub struct GlobeView {
    pub radius: f64,
    pub rotation: f64,
    pub tilt: f64,
}

type Unit = [f64; 3];

impl GlobeView {
    /// `lift` is the height above the ground as a share of the radius.
    pub fn point(&self, [latitude, longitude]: [f64; 2], lift: f64) -> GlobePoint {
        self.seen(self.unit([latitude, longitude]), lift)
    }

    fn unit(&self, [latitude, longitude]: [f64; 2]) -> Unit {
        let (sin_up, cos_up) = libm::sincos(latitude.to_radians());
        let (sin, cos) = libm::sincos((longitude - self.rotation).to_radians());
        [cos_up * sin, sin_up, cos_up * cos]
    }

    fn seen(&self, [x, y, z]: Unit, lift: f64) -> GlobePoint {
        let (sin, cos) = libm::sincos(self.tilt.to_radians());
        let radius = self.radius * (1.0 + lift);
        GlobePoint {
            x: radius * x,
            y: -radius * (y * cos - z * sin),
            front: y * sin + z * cos,
        }
    }

    /// The stretches of an arc that the globe doesn't hide.
    fn arc(&self, arc: &GlobeArc) -> Vec<BezPath> {
        let (from, to) = (self.unit(arc.from), self.unit(arc.to));
        let turn: f64 = (0..3).map(|axis| from[axis] * to[axis]).sum();
        let angle = libm::acos(turn.clamp(-1.0, 1.0)).max(1e-6);
        let highest = arc.height * (angle / PI) * 1.6;
        let mut stretches: Vec<BezPath> = Vec::new();
        let mut is_seen = false;
        for step in 0..=ARC_STEPS {
            let share = step as f64 / ARC_STEPS as f64 * arc.progress.min(1.0);
            let near = libm::sin((1.0 - share) * angle) / libm::sin(angle);
            let far = libm::sin(share * angle) / libm::sin(angle);
            let between = [0, 1, 2].map(|axis| near * from[axis] + far * to[axis]);
            let point = self.seen(between, highest * 4.0 * share * (1.0 - share));
            let is_outside = libm::hypot(point.x, point.y) > self.radius;
            if point.front <= 0.0 && !is_outside {
                is_seen = false;
                continue;
            }
            match stretches.last_mut().filter(|_| is_seen) {
                Some(path) => path.line_to((point.x, point.y)),
                None => {
                    let mut path = BezPath::new();
                    path.move_to((point.x, point.y));
                    stretches.push(path);
                }
            }
            is_seen = true;
        }
        stretches.retain(|path| path.elements().len() > 1);
        stretches
    }
}

impl Globe {
    pub(crate) fn view(&self) -> GlobeView {
        GlobeView {
            radius: self.radius,
            rotation: self.rotation,
            tilt: self.tilt,
        }
    }

    /// `middle` leads from the globe's middle to the canvas.
    pub(crate) fn commands(&self, middle: Affine) -> Vec<Command> {
        let radius = self.radius;
        let area = Rect::new(-radius, -radius, radius, radius);
        let ball = Geometry::Path(Arc::new(Ellipse::from_rect(area).to_path(CURVE_TOLERANCE)));
        let paint = |fill| Paint { fill, area };
        let view = self.view();
        let mut out = vec![Command::Fill {
            geometry: ball.clone(),
            place: middle,
            paint: paint(ball_fill(self.sphere)),
        }];
        let dots = self.land_dots(&view);
        if !dots.is_empty() {
            out.push(Command::Pieces {
                pieces: dots.into(),
                place: middle,
                opacity: 1.0,
            });
        }
        let rim = Fill::Linear {
            angle: 150.0,
            stops: vec![(0.0, self.rim), (1.0, self.rim.with_opacity(0.25))],
        };
        out.push(line(ball, middle, paint(rim), (radius * 0.006).max(1.0)));
        for arc in self.arcs.iter().filter(|arc| arc.progress > 0.0) {
            let color = || paint(Fill::Solid(arc.color));
            let stretches = view.arc(arc).into_iter();
            out.extend(
                stretches
                    .map(|path| line(Geometry::Path(Arc::new(path)), middle, color(), arc.width)),
            );
            let ends = arc_ends(arc, &view);
            if !ends.is_empty() {
                out.push(Command::Pieces {
                    pieces: ends.into(),
                    place: middle,
                    opacity: 1.0,
                });
            }
        }
        out
    }

    fn land_dots(&self, view: &GlobeView) -> Vec<Piece> {
        let size = self.radius * DOT * (USUAL_DOTS / self.dots.max(1) as f64).sqrt();
        let seen = land(self.dots).map(|place| view.point(place, 0.0));
        seen.filter(|point| point.front > 0.0)
            .map(|point| Piece {
                place: Affine::translate((point.x, point.y))
                    * Affine::scale(2.0 * size * uncut_maths::mix(0.55, 1.0, point.front)),
                color: self
                    .dot
                    .with_opacity(uncut_maths::mix(0.2, 1.0, point.front)),
                is_round: true,
            })
            .collect()
    }
}

fn ball_fill(color: Color) -> Fill {
    let shade = |share: f32| {
        let [r, g, b, a] = color.0;
        Color([r, g, b, (a * share).min(1.0)])
    };
    Fill::Radial {
        center: [0.36, 0.3],
        radius: [0.75, 0.75],
        stops: vec![(0.0, shade(2.2)), (0.55, shade(1.0)), (1.0, shade(0.6))],
    }
}

fn line(geometry: Geometry, place: Affine, paint: Paint, width: f64) -> Command {
    Command::Stroke {
        geometry,
        place,
        paint,
        line: StrokeLine {
            width,
            cap: Cap::Round,
            dash: Vec::new(),
        },
    }
}

fn arc_ends(arc: &GlobeArc, view: &GlobeView) -> Vec<Piece> {
    let ends = [(arc.from, true), (arc.to, arc.progress >= ARRIVED)];
    let there = ends.into_iter().filter(|(_, is_there)| *is_there);
    let seen = there.map(|(place, _)| view.point(place, 0.0));
    let seen = seen.filter(|point| point.front > 0.0);
    let ring = |point: GlobePoint, size: f64, color| Piece {
        place: Affine::translate((point.x, point.y)) * Affine::scale(size * arc.width),
        color,
        is_round: true,
    };
    seen.flat_map(|point| {
        let halo = arc.color.with_opacity(0.3);
        [ring(point, 7.9, halo), ring(point, 3.6, arc.color)]
    })
    .collect()
}

/// Latitude and longitude of the dots on land, on a spiral from pole to pole.
fn land(count: usize) -> impl Iterator<Item = [f64; 2]> {
    let golden = 180.0 * (3.0 - 5.0_f64.sqrt());
    let spiral = (0..count).map(move |index| {
        let up = 1.0 - (2.0 * index as f64 + 1.0) / count as f64;
        let around = (index as f64 * golden) % 360.0 - 180.0;
        [libm::asin(up).to_degrees(), around]
    });
    spiral.filter(|place| is_land(*place))
}

fn is_land([latitude, longitude]: [f64; 2]) -> bool {
    let along = |share: f64, count: usize| ((share * count as f64) as usize).min(count - 1);
    let row = along((90.0 - latitude) / 180.0, ROWS);
    let column = along((longitude + 180.0) / 360.0, COLUMNS);
    let bit = row * COLUMNS + column;
    LAND[bit / 8] & (128 >> (bit % 8)) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cities_stand_on_land_and_face_the_viewer_when_turned_to() {
        for city in [
            [52.23, 21.01],
            [-1.29, 36.82],
            [39.9, 116.4],
            [-33.45, -70.67],
        ] {
            assert!(is_land(city), "{city:?}");
        }
        for sea in [[0.0, -30.0], [30.0, -150.0], [-40.0, 80.0]] {
            assert!(!is_land(sea), "{sea:?}");
        }
        let view = GlobeView {
            radius: 100.0,
            rotation: 21.0,
            tilt: 52.0,
        };
        let front = view.point([52.0, 21.0], 0.0);
        assert!(front.x.abs() < 1e-9 && front.y.abs() < 1e-9 && front.front > 0.999_999);
        assert!(view.point([-52.0, -159.0], 0.0).front < -0.999_999);
        assert!(view.point([52.0, 41.0], 0.0).x > 10.0);
    }
}
