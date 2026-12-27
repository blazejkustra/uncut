//! Outlines with a depth: letters and paths, with rounded edges.

use std::f64::consts::FRAC_PI_2;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::float::simplify::SimplifyShape as _;
use kurbo::{BezPath, PathEl};
use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers};

use super::mesh::Triangles;

type Point = [f64; 2];
type Line = Vec<Point>;

const ROUND_EDGE: usize = 5;
/// Neighbours that turn less than this share one normal, as the cosine.
const SMOOTH: f64 = 0.8;
/// How far a sharp corner moves in, times the edge.
const MOST_MITRED: f64 = 2.5;
const UNFOLDINGS: usize = 8;
const SAME: f64 = 1e-6;

/// How an outline in y down becomes a body around its middle.
pub(super) struct Cast {
    /// This point of the outline becomes the middle.
    pub middle: Point,
    pub scale: f64,
    pub depth: f64,
    pub bevel: f64,
}

/// `flatness` is how far lines may lie from the curves of the outline.
pub(super) fn extruded(outline: &BezPath, flatness: f64, cast: &Cast) -> Triangles {
    let mut mesh = Triangles::closed();
    let rings: Vec<Ring> = merged(outline, flatness, cast)
        .into_iter()
        .filter_map(Ring::of)
        .collect();
    let front = cast.depth / 2.0;
    let edge = cast.bevel.clamp(0.0, front * 0.9);
    let insets: Vec<Line> = rings.iter().map(|ring| ring.moved_in(edge)).collect();
    let size = extent(&rings);
    let uv = |[x, y]: Point| [x / size[0] + 0.5, 0.5 - y / size[1]];
    for (ring, inset) in rings.iter().zip(&insets) {
        add_wall(&mut mesh, ring, inset, front, edge, &uv);
    }
    add_faces(&mut mesh, &insets, front, &uv);
    mesh
}

/// Outlines that don't cross, with y up. What is inside lies on the left of each.
fn merged(outline: &BezPath, flatness: f64, cast: &Cast) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    kurbo::flatten(outline, flatness, |element| match element {
        PathEl::MoveTo(at) => lines.push(vec![[at.x, at.y]]),
        PathEl::LineTo(at) => {
            if let Some(line) = lines.last_mut() {
                line.push([at.x, at.y]);
            }
        }
        _ => {}
    });
    for point in lines.iter_mut().flatten() {
        let [x, y] = *point;
        *point = [
            (x - cast.middle[0]) * cast.scale,
            (cast.middle[1] - y) * cast.scale,
        ];
    }
    lines.retain(|line| line.len() > 2);
    let shapes = lines.simplify_shape_as::<i64>(FillRule::NonZero);
    let mut merged = Vec::new();
    for shape in shapes {
        for (index, mut line) in shape.into_iter().enumerate() {
            let is_hole = index > 0;
            if (area(&line) < 0.0) != is_hole {
                line.reverse();
            }
            merged.push(line);
        }
    }
    merged
}

fn area(line: &[Point]) -> f64 {
    let next = line.iter().cycle().skip(1);
    let pairs = line.iter().zip(next);
    pairs.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0
}

fn extent(rings: &[Ring]) -> Point {
    let points = || rings.iter().flat_map(|ring| &ring.line);
    [0, 1].map(|axis| {
        let farthest = points().map(|point| point[axis].abs()).fold(0.0, f64::max);
        (2.0 * farthest).max(SAME)
    })
}

/// A closed line, with the way out of each of its sides.
struct Ring {
    line: Line,
    /// Of the side from each point to the next.
    out: Vec<Point>,
}

impl Ring {
    fn of(mut line: Line) -> Option<Self> {
        let is_same = |a: &Point, b: &Point| libm::hypot(a[0] - b[0], a[1] - b[1]) < SAME;
        line.dedup_by(|a, b| is_same(a, b));
        while line.len() > 1 && is_same(&line[0], &line[line.len() - 1]) {
            line.pop();
        }
        if line.len() < 3 {
            return None;
        }
        let out = (0..line.len()).map(|index| {
            let (from, to) = (line[index], line[(index + 1) % line.len()]);
            let [x, y] = [to[0] - from[0], to[1] - from[1]];
            let length = libm::hypot(x, y);
            [y / length, -x / length]
        });
        Some(Self {
            out: out.collect(),
            line,
        })
    }

    /// The cosine of the turn at a point, and the way out between its two sides.
    fn corner(&self, index: usize) -> (f64, Point) {
        let count = self.line.len();
        let (before, after) = (self.out[(index + count - 1) % count], self.out[index]);
        let sum = [before[0] + after[0], before[1] + after[1]];
        let length = libm::hypot(sum[0], sum[1]);
        let turn = before[0] * after[0] + before[1] * after[1];
        if length < SAME {
            return (turn, after);
        }
        (turn, sum.map(|part| part / length))
    }

    /// The normals at both ends of the side that starts at a point.
    fn normals(&self, index: usize) -> [Point; 2] {
        [index, (index + 1) % self.line.len()].map(|end| match self.corner(end) {
            (turn, out) if turn > SMOOTH => out,
            _ => self.out[index],
        })
    }

    /// Each point as far inside as the edge is wide. Sides too short for that become points.
    fn moved_in(&self, edge: f64) -> Line {
        let mut inset: Line = (0..self.line.len())
            .map(|index| {
                let (turn, out) = self.corner(index);
                let mitre = 1.0 / f64::midpoint(1.0, turn).max(SAME).sqrt();
                let reach = edge * mitre.min(MOST_MITRED);
                [0, 1].map(|axis| self.line[index][axis] - out[axis] * reach)
            })
            .collect();
        for _ in 0..UNFOLDINGS {
            if !self.unfold(&mut inset) {
                break;
            }
        }
        inset
    }

    /// Joins the ends of sides that point the other way after moving in.
    fn unfold(&self, inset: &mut Line) -> bool {
        let count = inset.len();
        let mut is_changed = false;
        for index in 0..count {
            let next = (index + 1) % count;
            let way = |line: &[Point]| [0, 1].map(|axis| line[next][axis] - line[index][axis]);
            let (before, after) = (way(&self.line), way(inset));
            if before[0] * after[0] + before[1] * after[1] < -SAME * SAME {
                let middle =
                    [0, 1].map(|axis| f64::midpoint(inset[index][axis], inset[next][axis]));
                inset[index] = middle;
                inset[next] = middle;
                is_changed = true;
            }
        }
        is_changed
    }
}

/// From the front edge around to the back one.
fn add_wall(
    mesh: &mut Triangles,
    ring: &Ring,
    inset: &[Point],
    front: f64,
    edge: f64,
    uv: &impl Fn(Point) -> Point,
) {
    let steps = if edge > 0.0 { ROUND_EDGE } else { 0 };
    let turned = |side: f64, step: usize| {
        let angle = FRAC_PI_2 * step as f64 / steps.max(1) as f64;
        let (sin, cos) = libm::sincos(angle);
        (side * sin, cos)
    };
    let mut levels: Vec<(f64, f64)> = (0..=steps).rev().map(|step| turned(1.0, step)).collect();
    levels.extend((0..=steps).map(|step| turned(-1.0, step)));
    for index in 0..ring.line.len() {
        let next = (index + 1) % ring.line.len();
        let normals = ring.normals(index);
        let mut above: Option<[u32; 2]> = None;
        for (level, (up, flat)) in levels.iter().enumerate() {
            let is_front = level <= steps;
            let side = if is_front { 1.0 } else { -1.0 };
            let z = side * (front - edge) + up * edge;
            let mut corner = |at: usize, normal: Point| {
                let place = [0, 1]
                    .map(|axis| uncut_maths::mix(inset[at][axis], ring.line[at][axis], *flat));
                let normal = [normal[0] * flat, normal[1] * flat, *up];
                mesh.add([place[0], place[1], z], normal, uv(place))
            };
            let below = [corner(index, normals[0]), corner(next, normals[1])];
            if let Some(above) = above {
                mesh.strip(above, below);
            }
            above = Some(below);
        }
    }
}

fn add_faces(mesh: &mut Triangles, rings: &[Line], front: f64, uv: &impl Fn(Point) -> Point) {
    let mut path = Path::builder();
    let at = |place: &Point| point(place[0] as f32, place[1] as f32);
    for ring in rings {
        path.begin(at(&ring[0]));
        for place in &ring[1..] {
            path.line_to(at(place));
        }
        path.end(true);
    }
    let mut flat: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
    let mut builder =
        BuffersBuilder::new(&mut flat, |corner: FillVertex| corner.position().to_array());
    let options = FillOptions::non_zero().with_tolerance(1e-4);
    let cut = FillTessellator::new().tessellate_path(&path.build(), &options, &mut builder);
    if cut.is_err() {
        return;
    }
    for facing in [1.0, -1.0] {
        let first = mesh.corners.len() as u32;
        for place in &flat.vertices {
            let [x, y] = place.map(f64::from);
            mesh.add([x, y, facing * front], [0.0, 0.0, facing], uv([x, y]));
        }
        for face in flat.indices.as_chunks::<3>().0 {
            let corner = |index: u32| flat.vertices[index as usize].map(f64::from);
            let is_against_clock = area(&[face[0], face[1], face[2]].map(corner)) > 0.0;
            let [a, b, c] = [face[0], face[1], face[2]].map(|index| first + index);
            if is_against_clock == (facing > 0.0) {
                mesh.indices.extend([a, b, c]);
            } else {
                mesh.indices.extend([a, c, b]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cast(bevel: f64) -> Cast {
        Cast {
            middle: [5.0, 5.0],
            scale: 0.1,
            depth: 0.4,
            bevel,
        }
    }

    #[test]
    fn shapes_that_overlap_have_no_walls_inside_and_holes_stay_open() {
        let overlapping = "M0 0H6V10H0Z M4 0H10V10H4Z M3 3V7H7V3Z";
        let outline = BezPath::from_svg(overlapping).expect("a path");
        let lines = merged(&outline, 0.01, &cast(0.0));
        let mut areas: Vec<f64> = lines.iter().map(|line| area(line)).collect();
        areas.sort_by(f64::total_cmp);
        let wanted = [-0.04, -0.04, 1.0];
        assert_eq!(areas.len(), wanted.len(), "{lines:?}");
        for (area, wanted) in areas.iter().zip(wanted) {
            assert!((area - wanted).abs() < 1e-6, "{areas:?}");
        }
        let mesh = extruded(&outline, 0.01, &cast(0.02));
        assert!((mesh.high[2] - 0.2).abs() < 1e-9 && (mesh.low[0] + 0.5).abs() < 1e-6);
    }

    #[test]
    fn an_edge_wider_than_a_thin_shape_folds_nothing_over() {
        let thin = BezPath::from_svg("M0 0H10V0.1L0 0.1Z").expect("a path");
        let ring = Ring::of(merged(&thin, 0.01, &cast(0.0)).remove(0)).expect("a ring");
        let inset = ring.moved_in(0.05);
        assert!(area(&inset) >= -1e-9, "{inset:?}");
    }
}
