//! Solids in three directions, seen by a camera: x to the right, y up, z towards the viewer.

mod arrange;
mod extrude;
mod matrix;
mod mesh;

use std::sync::Arc;

pub use arrange::{Map, Part, SpaceDrawing};
pub use matrix::{Matrix, Vector};
pub use mesh::{Corner, Triangles};

pub(crate) use arrange::Meshes;

use crate::node::{Color, Node};
use crate::text::TextNode;

/// The part of the depth that a camera sees.
const NEAR: f64 = 0.05;
const FAR: f64 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub position: Vector,
    pub target: Vector,
    /// The angle that the height of the picture spans, in degrees.
    pub fov: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 8.0],
            target: [0.0; 3],
            fov: 32.0,
        }
    }
}

impl Camera {
    /// From the world to a picture from -1 to 1, with y up and depths from 0 to 1.
    pub fn view(&self, aspect: f64) -> Matrix {
        Matrix::perspective(self.fov, aspect, NEAR, FAR)
            .then_inner(&Matrix::looking(self.position, self.target))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Where it is, or for light that comes from far away, the direction it comes from.
    pub position: Vector,
    pub is_point: bool,
    pub intensity: f64,
    pub color: Color,
    pub casts_shadow: bool,
}

/// What surrounds the solids, seen only in their reflections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Environment {
    #[default]
    Studio,
    Soft,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    pub camera: Camera,
    pub environment: Environment,
    pub lamps: Vec<Lamp>,
    pub solids: Vec<Solid>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub color: Color,
    pub metalness: f64,
    pub roughness: f64,
    pub emissive: Option<Color>,
    pub is_unlit: bool,
    /// Drawn onto the surface. It needs a width and a height.
    pub map: Option<Box<Node>>,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: Color([1.0; 4]),
            metalness: 0.0,
            roughness: 0.5,
            emissive: None,
            is_unlit: false,
            map: None,
        }
    }
}

/// Turns in degrees about z, then y, then x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: Vector,
    pub rotation: Vector,
    pub scale: Vector,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

impl Pose {
    pub(crate) fn matrix(&self) -> Matrix {
        Matrix::moved(self.position)
            .then_inner(&Matrix::turned(self.rotation))
            .then_inner(&Matrix::scaled(self.scale))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub id: Option<Arc<str>>,
    pub pose: Pose,
    pub opacity: f64,
    pub material: Material,
    pub form: Form,
}

/// Every one of them has its middle at the position of its solid.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    Group(Vec<Solid>),
    Box {
        size: Vector,
        radius: f64,
    },
    Plane {
        size: [f64; 2],
        radius: f64,
    },
    Sphere {
        radius: f64,
    },
    /// Standing upright.
    Cylinder {
        /// At the top and at the bottom.
        radii: [f64; 2],
        height: f64,
        bevel: f64,
    },
    /// Lying in the plane of the picture.
    Ring {
        radius: f64,
        tube: f64,
    },
    Letters(Box<Letters3d>),
    Path {
        data: Arc<str>,
        /// The box it is fitted into.
        size: [f64; 2],
        depth: f64,
        bevel: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Letters3d {
    /// Its size is in units of the space.
    pub text: TextNode,
    pub depth: f64,
    pub bevel: f64,
    /// How each letter stands about its own middle. Empty for a text in one piece.
    pub moves: Vec<LetterMove>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterMove {
    pub pose: Pose,
    pub opacity: f64,
    pub color: Option<Color>,
}
