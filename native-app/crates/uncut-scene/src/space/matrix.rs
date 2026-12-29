//! Places in three directions: x to the right, y up, z towards the viewer.

pub type Vector = [f64; 3];

pub(crate) fn minus(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn length(a: Vector) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: Vector, otherwise: Vector) -> Vector {
    match length(a) {
        long if long > 1e-9 => a.map(|part| part / long),
        _ => otherwise,
    }
}

/// Four columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [[f64; 4]; 4]);

impl Matrix {
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    pub fn moved([x, y, z]: Vector) -> Self {
        let mut own = Self::IDENTITY;
        own.0[3] = [x, y, z, 1.0];
        own
    }

    pub fn scaled([x, y, z]: Vector) -> Self {
        let mut own = Self::IDENTITY;
        own.0[0][0] = x;
        own.0[1][1] = y;
        own.0[2][2] = z;
        own
    }

    /// Degrees about z, then y, then x.
    pub fn turned(degrees: Vector) -> Self {
        let [(sin_x, cos_x), (sin_y, cos_y), (sin_z, cos_z)] =
            degrees.map(|angle| libm::sincos(angle.to_radians()));
        let about_x = Self([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, cos_x, sin_x, 0.0],
            [0.0, -sin_x, cos_x, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        let about_y = Self([
            [cos_y, 0.0, -sin_y, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [sin_y, 0.0, cos_y, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        let about_z = Self([
            [cos_z, sin_z, 0.0, 0.0],
            [-sin_z, cos_z, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        about_x.then_inner(&about_y).then_inner(&about_z)
    }

    /// Does `inner` first and this after it.
    #[must_use]
    pub fn then_inner(&self, inner: &Self) -> Self {
        Self(inner.0.map(|column| self.carry(column)))
    }

    pub fn carry(&self, point: [f64; 4]) -> [f64; 4] {
        [0, 1, 2, 3].map(|row| (0..4).map(|at| self.0[at][row] * point[at]).sum())
    }

    pub fn point(&self, [x, y, z]: Vector) -> Vector {
        let [x, y, z, _] = self.carry([x, y, z, 1.0]);
        [x, y, z]
    }

    /// Below 0 when it turns things inside out.
    pub fn volume(&self) -> f64 {
        let [x, y, z] = self.axes();
        dot(cross(x, y), z)
    }

    fn axes(&self) -> [Vector; 3] {
        [0, 1, 2].map(|at| [self.0[at][0], self.0[at][1], self.0[at][2]])
    }

    /// How much larger it makes things, where it does so most.
    pub fn growth(&self) -> f64 {
        self.axes().map(length).into_iter().fold(0.0, f64::max)
    }

    /// Where it turns what stands upright on a surface.
    #[must_use]
    pub fn of_normals(&self) -> Self {
        let [x, y, z] = self.axes();
        let volume = self.volume();
        let sides = [cross(y, z), cross(z, x), cross(x, y)];
        let [x, y, z] = sides.map(|side| side.map(|part| part / volume));
        Self([
            [x[0], x[1], x[2], 0.0],
            [y[0], y[1], y[2], 0.0],
            [z[0], z[1], z[2], 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// From the world to what an eye sees that looks at a point.
    pub fn looking(from: Vector, at: Vector) -> Self {
        let back = unit(minus(from, at), [0.0, 0.0, 1.0]);
        let up = if back[1].abs() > 0.999 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = unit(cross(up, back), [1.0, 0.0, 0.0]);
        let up = cross(back, right);
        Self([
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(right, from), -dot(up, from), -dot(back, from), 1.0],
        ])
    }

    /// Onto a picture whose height spans this angle, with depths from 0 to 1.
    pub fn perspective(degrees: f64, aspect: f64, near: f64, far: f64) -> Self {
        let tall = 1.0 / libm::tan(degrees.to_radians() / 2.0);
        Self([
            [tall / aspect, 0.0, 0.0, 0.0],
            [0.0, tall, 0.0, 0.0],
            [0.0, 0.0, far / (near - far), -1.0],
            [0.0, 0.0, near * far / (near - far), 0.0],
        ])
    }
}
