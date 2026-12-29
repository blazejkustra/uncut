//! Solids as triangles.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use super::matrix::{Vector, length, minus};

const ACROSS: u32 = 96;
const DOWN: u32 = 64;
const ROUND_CORNER: usize = 24;
const ROUND_EDGE: usize = 10;
/// A box keeps some of each side flat.
const MOST_ROUNDED: f64 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// Their corners go against the clock as seen from outside.
#[derive(Debug, Default, PartialEq)]
pub struct Triangles {
    /// The same for the same triangles, for the caches of whoever draws them.
    pub key: u64,
    pub corners: Vec<Corner>,
    pub indices: Vec<u32>,
    /// Whether nothing of the inside can be seen.
    pub is_closed: bool,
    /// How many times as long as the body is wide a map lies around it.
    pub wrap: f64,
    pub low: Vector,
    pub high: Vector,
}

impl Triangles {
    pub(super) fn closed() -> Self {
        Self {
            is_closed: true,
            wrap: 1.0,
            ..Self::default()
        }
    }

    /// One that turns about its middle.
    fn round() -> Self {
        Self {
            wrap: PI,
            ..Self::closed()
        }
    }

    pub(super) fn add(&mut self, position: Vector, normal: Vector, uv: [f64; 2]) -> u32 {
        let index = self.corners.len() as u32;
        if index == 0 {
            (self.low, self.high) = (position, position);
        }
        for axis in 0..3 {
            self.low[axis] = self.low[axis].min(position[axis]);
            self.high[axis] = self.high[axis].max(position[axis]);
        }
        self.corners.push(Corner {
            position: position.map(|value| value as f32),
            normal: normal.map(|value| value as f32),
            uv: uv.map(|value| value as f32),
        });
        index
    }

    /// A face between two edges, the first above the second.
    pub(super) fn strip(&mut self, [a, b]: [u32; 2], [c, d]: [u32; 2]) {
        self.indices.extend([a, c, d, a, d, b]);
    }

    pub fn middle(&self) -> Vector {
        [0, 1, 2].map(|axis| (self.low[axis] + self.high[axis]) / 2.0)
    }

    /// The radius of a ball around all of it.
    pub fn reach(&self) -> f64 {
        length(minus(self.high, self.low)) / 2.0
    }
}

/// A point of an outline and the way out of it.
struct Edge {
    at: [f64; 2],
    out: [f64; 2],
}

fn steps_for(radius: f64) -> usize {
    if radius > 0.0 { ROUND_CORNER } else { 1 }
}

/// Against the clock from the right.
fn rounded_outline([width, height]: [f64; 2], radius: f64, steps: usize) -> Vec<Edge> {
    let radius = radius.min(width / 2.0).min(height / 2.0).max(0.0);
    let corners = [
        (1.0, 1.0, 0.0),
        (-1.0, 1.0, 90.0),
        (-1.0, -1.0, 180.0),
        (1.0, -1.0, 270.0),
    ];
    let mut outline = Vec::with_capacity(4 * (steps + 1));
    for (right, up, start) in corners {
        let middle = [right * (width / 2.0 - radius), up * (height / 2.0 - radius)];
        for step in 0..=steps {
            let angle: f64 = start + 90.0 * step as f64 / steps as f64;
            let (sin, cos) = libm::sincos(angle.to_radians());
            outline.push(Edge {
                at: [middle[0] + radius * cos, middle[1] + radius * sin],
                out: [cos, sin],
            });
        }
    }
    outline
}

/// A flat face around the middle.
fn add_face(mesh: &mut Triangles, outline: &[Edge], z: f64, facing: f64, size: [f64; 2]) {
    let normal = [0.0, 0.0, facing];
    let middle = mesh.add([0.0, 0.0, z], normal, [0.5, 0.5]);
    for edge in outline {
        let [x, y] = edge.at;
        let across = 0.5 + facing * x / size[0];
        mesh.add([x, y, z], normal, [across, 0.5 - y / size[1]]);
    }
    let count = outline.len() as u32;
    for index in 0..count {
        let (a, b) = (middle + 1 + index, middle + 1 + (index + 1) % count);
        let (a, b) = if facing > 0.0 { (a, b) } else { (b, a) };
        mesh.indices.extend([middle, a, b]);
    }
}

pub(super) fn plane(size: [f64; 2], radius: f64) -> Triangles {
    let mut mesh = Triangles {
        is_closed: false,
        ..Triangles::closed()
    };
    add_face(
        &mut mesh,
        &rounded_outline(size, radius, steps_for(radius)),
        0.0,
        1.0,
        size,
    );
    mesh
}

/// The corners of its front are as round as asked, its edges as far as its depth allows.
pub(super) fn rounded_box([width, height, depth]: Vector, radius: f64) -> Triangles {
    let radius = radius.max(0.0);
    let edge = radius.min(MOST_ROUNDED * width.min(height).min(depth));
    let flat = [width - 2.0 * edge, height - 2.0 * edge];
    let outline = rounded_outline(flat, radius - edge, steps_for(radius));
    let steps = if edge > 0.0 { ROUND_EDGE } else { 0 };
    let mut mesh = Triangles::closed();
    let mut rings: Vec<[f64; 3]> = Vec::new();
    for side in [1.0, -1.0] {
        for step in 0..=steps {
            let turn = FRAC_PI_2 * step as f64 / steps.max(1) as f64;
            let angle = match (steps, side > 0.0) {
                (0, _) => 0.0,
                (_, true) => FRAC_PI_2 - turn,
                (_, false) => turn,
            };
            let (sin, cos) = libm::sincos(angle);
            rings.push([cos, side * sin, side * (depth / 2.0 - edge)]);
        }
    }
    let count = outline.len() as u32;
    let uv = |x: f64, y: f64| [x / width + 0.5, 0.5 - y / height];
    for [flat, up, z] in &rings {
        for point in &outline {
            let [x, y] = [0, 1].map(|axis| point.at[axis] + point.out[axis] * edge * flat);
            let normal = [point.out[0] * flat, point.out[1] * flat, *up];
            mesh.add([x, y, z + up * edge], normal, uv(x, y));
        }
    }
    add_rings(&mut mesh, 0, rings.len() as u32, count);
    add_face(&mut mesh, &outline, depth / 2.0, 1.0, [width, height]);
    add_face(&mut mesh, &outline, -depth / 2.0, -1.0, [width, height]);
    mesh
}

/// Faces between closed rings of corners, the first on top.
fn add_rings(mesh: &mut Triangles, first: u32, rings: u32, count: u32) {
    for ring in 0..rings - 1 {
        let (above, below) = (first + ring * count, first + (ring + 1) * count);
        for index in 0..count {
            let next = (index + 1) % count;
            mesh.strip([above + index, above + next], [below + index, below + next]);
        }
    }
}

/// A grid of corners, `across` + 1 in a line.
fn add_grid(mesh: &mut Triangles, first: u32, across: u32, down: u32) {
    let line = across + 1;
    for row in 0..down {
        for column in 0..across {
            let above = first + row * line + column;
            let below = above + line;
            mesh.strip([above, above + 1], [below, below + 1]);
        }
    }
}

pub(super) fn sphere(radius: f64) -> Triangles {
    let mut mesh = Triangles::round();
    for row in 0..=DOWN {
        let down = f64::from(row) / f64::from(DOWN);
        let (sin_down, cos_down) = libm::sincos(down * PI);
        for column in 0..=ACROSS {
            let across = f64::from(column) / f64::from(ACROSS);
            let (sin, cos) = libm::sincos(across * TAU);
            let normal = [-sin * sin_down, cos_down, -cos * sin_down];
            mesh.add(normal.map(|part| part * radius), normal, [across, down]);
        }
    }
    add_grid(&mut mesh, 0, ACROSS, DOWN);
    mesh
}

pub(super) fn ring(radius: f64, tube: f64) -> Triangles {
    let mut mesh = Triangles::round();
    for row in 0..=DOWN {
        let down = f64::from(row) / f64::from(DOWN);
        let (sin_down, cos_down) = libm::sincos(down * TAU);
        for column in 0..=ACROSS {
            let across = f64::from(column) / f64::from(ACROSS);
            let (sin, cos) = libm::sincos(across * TAU);
            let normal = [cos * cos_down, sin * cos_down, -sin_down];
            let out = radius + tube * cos_down;
            let position = [cos * out, sin * out, -tube * sin_down];
            mesh.add(position, normal, [across, down]);
        }
    }
    add_grid(&mut mesh, 0, ACROSS, DOWN);
    mesh
}

/// A line from the middle of the top around to the middle of the bottom.
fn profile([top, bottom]: [f64; 2], height: f64, bevel: f64) -> Vec<([f64; 2], [f64; 2])> {
    let half = height / 2.0;
    let slant = libm::hypot(height, bottom - top).max(1e-9);
    let side = [height / slant, (bottom - top) / slant];
    let lean = libm::atan2(side[1], side[0]);
    let mut line = Vec::new();
    for (radius, end) in [(top, 1.0), (bottom, -1.0)] {
        let edge = bevel.max(0.0).min(MOST_ROUNDED * radius.min(half));
        let mut corner = Vec::new();
        if radius > 0.0 {
            corner.push(([0.0, end * half], [0.0, end]));
            corner.push(([radius - edge, end * half], [0.0, end]));
        }
        if edge > 0.0 {
            let from = end * FRAC_PI_2;
            for step in 0..=ROUND_EDGE {
                let angle = from + (lean - from) * step as f64 / ROUND_EDGE as f64;
                let (sin, cos) = libm::sincos(angle);
                let middle = [radius - edge, end * (half - edge)];
                corner.push(([middle[0] + edge * cos, middle[1] + edge * sin], [cos, sin]));
            }
        } else {
            corner.push(([radius, end * half], side));
        }
        if end < 0.0 {
            corner.reverse();
        }
        line.extend(corner);
    }
    line
}

pub(super) fn cylinder(radii: [f64; 2], height: f64, bevel: f64) -> Triangles {
    let line = profile(radii, height, bevel);
    let mut mesh = Triangles::round();
    for ([out, y], [normal_out, normal_y]) in &line {
        for column in 0..=ACROSS {
            let across = f64::from(column) / f64::from(ACROSS);
            let (sin, cos) = libm::sincos(across * TAU);
            let normal = [-sin * normal_out, *normal_y, -cos * normal_out];
            let position = [-sin * out, *y, -cos * out];
            mesh.add(position, normal, [across, 0.5 - y / height]);
        }
    }
    add_grid(&mut mesh, 0, ACROSS, line.len() as u32 - 1);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::matrix::dot;

    /// Of a closed body whose faces look outwards.
    fn volume(mesh: &Triangles) -> f64 {
        let corner = |index: u32| mesh.corners[index as usize].position.map(f64::from);
        let faces = mesh.indices.as_chunks::<3>().0.iter().map(|face| {
            let [a, b, c] = [corner(face[0]), corner(face[1]), corner(face[2])];
            let cross = [
                b[1] * c[2] - b[2] * c[1],
                b[2] * c[0] - b[0] * c[2],
                b[0] * c[1] - b[1] * c[0],
            ];
            dot(a, cross) / 6.0
        });
        faces.sum()
    }

    #[test]
    fn solids_are_as_large_as_asked_and_look_outwards() {
        let near = |mesh: &Triangles, wanted: f64| {
            let found = volume(mesh);
            assert!((found / wanted - 1.0).abs() < 0.01, "{found} not {wanted}");
            for corner in &mesh.corners {
                let normal = corner.normal.map(f64::from);
                assert!((length(normal) - 1.0).abs() < 1e-3, "{normal:?}");
            }
        };
        near(&rounded_box([2.0, 3.0, 0.5], 0.0), 3.0);
        near(&rounded_box([2.0, 3.0, 0.5], 0.01), 3.0);
        near(&sphere(1.0), 4.0 / 3.0 * PI);
        near(&ring(1.0, 0.25), 2.0 * PI * PI * 0.0625);
        near(&cylinder([1.0, 1.0], 2.0, 0.0), 2.0 * PI);
        near(&cylinder([0.0, 1.0], 3.0, 0.0), PI);
        near(&cylinder([1.0, 1.0], 2.0, 0.02), 2.0 * PI);
        let mesh = rounded_box([2.0, 3.0, 0.5], 0.2);
        assert_eq!(
            (mesh.low, mesh.high),
            ([-1.0, -1.5, -0.25], [1.0, 1.5, 0.25])
        );
    }
}
