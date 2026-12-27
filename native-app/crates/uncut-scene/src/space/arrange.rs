//! From solids within solids to a flat list of triangles, each with its place in the world.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher as _};
use std::ops::Range;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Point, Rect, Shape as _};

use super::extrude::{Cast, extruded};
use super::matrix::Matrix;
use super::mesh::{Triangles, cylinder, plane, ring, rounded_box, sphere};
use super::{Camera, Environment, Form, Lamp, LetterMove, Letters3d, Material, Pose, Solid, Space};
use crate::digest::Digest;
use crate::draw::Command;
use crate::node::{Color, Node};
use crate::on_pixels::Grid;
use crate::resolve::{Resolver, Scene, SceneError};
use crate::text::{Laid, Run, TextNode, TextWidth, outline_of};

const MOST_KEPT: usize = 512;
/// Letters are laid out at this size, whatever theirs is in the space.
const LAID_OUT: f64 = 100.0;
const LETTER_FLATNESS: f64 = 0.03;
/// As a share of the longer side.
const PATH_FLATNESS: f64 = 0.0004;
/// A body needs some depth in every direction.
const THINNEST: f64 = 1e-5;

/// A space as it is drawn.
#[derive(Debug)]
pub struct SpaceDrawing {
    pub camera: Camera,
    pub environment: Environment,
    pub lamps: Vec<Lamp>,
    pub parts: Vec<Part>,
    pub maps: Vec<Map>,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub mesh: Arc<Triangles>,
    /// From the solid's own units to the world.
    pub place: Matrix,
    /// Its opacity is that of the part.
    pub color: Color,
    pub emissive: Option<Color>,
    pub metalness: f64,
    pub roughness: f64,
    pub is_unlit: bool,
    /// An entry of `SpaceDrawing::maps`.
    pub map: Option<usize>,
}

/// A flat drawing that lies on a surface.
#[derive(Debug)]
pub struct Map {
    pub commands: Vec<Command>,
    pub size: [f64; 2],
}

impl SpaceDrawing {
    /// Around all that is seen of it, in the pixels of its box. None when nothing is.
    pub fn seen(&self, [width, height]: [f64; 2]) -> Option<Rect> {
        let whole = Rect::new(0.0, 0.0, width, height);
        let view = self.camera.view(width / height);
        let mut seen: Option<Rect> = None;
        for part in &self.parts {
            let place = view.then_inner(&part.place);
            for corner in part.mesh.box_corners() {
                let Some(at) = on_picture(&place, corner, [width, height]) else {
                    return Some(whole);
                };
                let dot = Rect::from_points(at, at);
                seen = Some(seen.map_or(dot, |all| all.union(dot)));
            }
        }
        let seen = seen?.inflate(1.0, 1.0);
        crate::draw::overlap(seen, whole).filter(|both| both.area() > 0.0)
    }

    /// How many pixels of the box a pixel of a map covers, where it covers most.
    pub fn map_growth(&self, map: usize, size: [f64; 2]) -> f64 {
        let view = self.camera.view(size[0] / size[1]);
        let own = self.maps[map].size;
        let parts = self.parts.iter().filter(|part| part.map == Some(map));
        let growths = parts.map(|part| {
            let place = view.then_inner(&part.place);
            let (low, high) = (part.mesh.low, part.mesh.high);
            let front = [
                [low[0], high[1]],
                [high[0], high[1]],
                [high[0], low[1]],
                [low[0], low[1]],
            ];
            let seen = front.map(|[x, y]| on_picture(&place, [x, y, high[2]], size));
            let side = |from: Option<Point>, to: Option<Point>, long: f64| {
                let way = from.zip(to).map(|(from, to)| from.distance(to));
                way.unwrap_or(size[0].max(size[1])) * part.mesh.wrap / long
            };
            let across = side(seen[0], seen[1], own[0]).max(side(seen[3], seen[2], own[0]));
            let down = side(seen[0], seen[3], own[1]).max(side(seen[1], seen[2], own[1]));
            across.max(down)
        });
        growths.fold(0.0, f64::max)
    }

    /// The longest way that any part of it goes to its place in another drawing.
    pub(crate) fn moved(&self, other: &Self, size: [f64; 2]) -> f64 {
        let views = [self, other].map(|space| space.camera.view(size[0] / size[1]));
        let ways = self.parts.iter().zip(&other.parts).flat_map(|(one, two)| {
            let places = [
                views[0].then_inner(&one.place),
                views[1].then_inner(&two.place),
            ];
            let ends = one.mesh.box_corners().zip(two.mesh.box_corners());
            ends.filter_map(move |(from, to)| {
                let from = on_picture(&places[0], from, size)?;
                Some(from.distance(on_picture(&places[1], to, size)?))
            })
        });
        ways.fold(0.0, f64::max)
    }
}

/// None for a point behind the camera.
fn on_picture(place: &Matrix, [x, y, z]: [f64; 3], size: [f64; 2]) -> Option<Point> {
    let [x, y, _, w] = place.carry([x, y, z, 1.0]);
    let from_middle = |along: f64, side: f64| (along / w).mul_add(0.5, 0.5) * side;
    (w > super::NEAR).then(|| Point::new(from_middle(x, size[0]), from_middle(-y, size[1])))
}

impl Triangles {
    /// Of the box around it.
    pub fn box_corners(&self) -> impl Iterator<Item = [f64; 3]> + use<> {
        let ends = [self.low, self.high];
        (0..8).map(move |corner: usize| [0, 1, 2].map(|axis| ends[(corner >> axis) & 1][axis]))
    }
}

/// The triangles made so far.
#[derive(Default)]
pub(crate) struct Meshes(HashMap<u64, Arc<Triangles>>);

impl Meshes {
    fn of(&mut self, key: u64, make: impl FnOnce() -> Triangles) -> Arc<Triangles> {
        if let Some(mesh) = self.0.get(&key) {
            return Arc::clone(mesh);
        }
        if self.0.len() >= MOST_KEPT {
            self.0.clear();
        }
        let mesh = Arc::new(Triangles { key, ..make() });
        self.0.insert(key, Arc::clone(&mesh));
        mesh
    }
}

fn key_of(parts: &impl Digest) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.digest(&mut hasher);
    hasher.finish()
}

/// What a solid takes over from those around it.
#[derive(Clone, Copy)]
struct Around {
    place: Matrix,
    opacity: f64,
}

impl Resolver {
    pub(crate) fn space(
        &mut self,
        space: &Space,
        scene: &mut Scene,
    ) -> Result<SpaceDrawing, SceneError> {
        scene.check_space(space)?;
        let mut drawing = SpaceDrawing {
            camera: space.camera,
            environment: space.environment,
            lamps: space.lamps.clone(),
            parts: Vec::new(),
            maps: Vec::new(),
        };
        let around = Around {
            place: Matrix::IDENTITY,
            opacity: 1.0,
        };
        self.add_solids(&space.solids, around, scene, &mut drawing)?;
        Ok(drawing)
    }

    fn add_solids(
        &mut self,
        solids: &[Solid],
        around: Around,
        scene: &mut Scene,
        out: &mut SpaceDrawing,
    ) -> Result<(), SceneError> {
        for (index, solid) in solids.iter().enumerate() {
            let name = solid.id.as_deref();
            scene.enter_solid(solid, name.map_or_else(|| index.to_string(), str::to_owned))?;
            let own = Around {
                place: around.place.then_inner(&solid.pose.matrix()),
                opacity: around.opacity * solid.opacity,
            };
            let is_flat = solid.pose.scale.iter().any(|scale| scale.abs() < THINNEST);
            if own.opacity > 0.0 && !is_flat {
                match &solid.form {
                    Form::Group(solids) => self.add_solids(solids, own, scene, out)?,
                    _ => self.add_body(solid, own, scene, out)?,
                }
            }
            scene.leave_solid();
        }
        Ok(())
    }

    fn add_body(
        &mut self,
        solid: &Solid,
        around: Around,
        scene: &mut Scene,
        out: &mut SpaceDrawing,
    ) -> Result<(), SceneError> {
        let map = match &solid.material.map {
            Some(node) => {
                out.maps.push(self.map(node, scene)?);
                Some(out.maps.len() - 1)
            }
            None => None,
        };
        let look = |mesh, own: Around, color: Option<Color>| Part {
            mesh,
            place: own.place,
            color: color
                .unwrap_or(solid.material.color)
                .with_opacity(own.opacity),
            emissive: solid.material.emissive,
            metalness: solid.material.metalness,
            roughness: solid.material.roughness,
            is_unlit: solid.material.is_unlit,
            map,
        };
        let first = out.parts.len();
        if let Form::Letters(letters) = &solid.form {
            for body in self.letters(letters, scene)? {
                let own = Around {
                    place: around.place.then_inner(&body.place),
                    opacity: around.opacity * body.opacity,
                };
                out.parts.push(look(body.mesh, own, body.color));
            }
        } else {
            let mesh = self.mesh(&solid.form, scene)?;
            out.parts.push(look(mesh, around, None));
        }
        let made = out.parts[first..].iter();
        scene.count_triangles(made.map(|part| part.mesh.indices.len() / 3).sum())
    }

    fn map(&mut self, node: &Node, scene: &mut Scene) -> Result<Map, SceneError> {
        let around = std::mem::replace(&mut scene.grid, Grid::NONE);
        scene.path.push("map".to_owned());
        let mut commands = Vec::new();
        scene.enter(node)?;
        let measured = self.measure(node, scene)?;
        let size = measured.size;
        if size.iter().any(|side| *side <= 0.0) {
            return Err(scene.refuse("needs w and h"));
        }
        let corner = [node.anchor[0] * size[0], node.anchor[1] * size[1]];
        self.put(
            node,
            corner,
            &measured,
            Affine::IDENTITY,
            scene,
            &mut commands,
        )?;
        scene.leave();
        scene.path.pop();
        scene.grid = around;
        Ok(Map { commands, size })
    }

    fn mesh(&mut self, form: &Form, scene: &Scene) -> Result<Arc<Triangles>, SceneError> {
        if let Form::Path {
            data,
            size,
            depth,
            bevel,
        } = form
        {
            let path = self.path(data, scene)?;
            let make = || fitted(&path, *size, *depth, *bevel);
            return Ok(self.meshes.of(key_of(form), make));
        }
        let make = || match form {
            Form::Box { size, radius } => rounded_box(*size, *radius),
            Form::Plane { size, radius } => plane(*size, *radius),
            Form::Sphere { radius } => sphere(*radius),
            Form::Cylinder {
                radii,
                height,
                bevel,
            } => cylinder(*radii, *height, *bevel),
            Form::Ring { radius, tube } => ring(*radius, *tube),
            Form::Group(_) | Form::Letters(_) | Form::Path { .. } => Triangles::default(),
        };
        Ok(self.meshes.of(key_of(form), make))
    }

    fn letters(&mut self, own: &Letters3d, scene: &mut Scene) -> Result<Vec<Body>, SceneError> {
        let style = &own.text.style;
        scene.check_letters(&own.text.text, style.size)?;
        let scale = style.size / LAID_OUT;
        let mut text = own.text.clone();
        text.style.size = LAID_OUT;
        text.style.width = TextWidth::Unbroken;
        let laid = self.text.lay_out(&text);
        let whole = [laid.size[0] / 2.0, laid.size[1] / 2.0];
        let key = key_of(&text);
        let bodies = bodies_of(own, &laid);
        let made = bodies.into_iter().zip(0_usize..).map(|(piece, index)| {
            let middle = piece.middle.unwrap_or(whole);
            let cast = Cast {
                middle,
                scale,
                depth: own.depth,
                bevel: own.bevel,
            };
            let is_whole = own.moves.is_empty();
            let key = key_of(&(((key, scale), (own.depth, own.bevel)), (is_whole, index)));
            let mesh = self.meshes.of(key, || {
                let mut outline = BezPath::new();
                for (run, glyphs) in &piece.glyphs {
                    let run: &Run = &laid.runs[*run];
                    outline.extend(outline_of(run, &run.glyphs[glyphs.clone()]));
                }
                extruded(&outline, LETTER_FLATNESS, &cast)
            });
            let away = [
                (middle[0] - whole[0]) * scale,
                (whole[1] - middle[1]) * scale,
                0.0,
            ];
            Body {
                mesh,
                place: Matrix::moved(away).then_inner(&piece.own.pose.matrix()),
                opacity: piece.own.opacity,
                color: piece.own.color.or(piece.color),
            }
        });
        let is_there = |body: &Body| {
            body.opacity > 0.0 && !body.mesh.indices.is_empty() && body.place.volume().abs() > 0.0
        };
        Ok(made.filter(is_there).collect())
    }
}

/// The path as large as its box allows, around its middle.
fn fitted(path: &BezPath, size: [f64; 2], depth: f64, bevel: f64) -> Triangles {
    let area = path.bounding_box();
    let sides = [area.width(), area.height()];
    let scales = [0, 1].map(|axis| size[axis] / sides[axis].max(1e-9));
    let middle = area.center();
    let cast = Cast {
        middle: [middle.x, middle.y],
        scale: scales[0].min(scales[1]),
        depth,
        bevel,
    };
    extruded(path, sides[0].max(sides[1]) * PATH_FLATNESS, &cast)
}

struct Body {
    mesh: Arc<Triangles>,
    place: Matrix,
    opacity: f64,
    color: Option<Color>,
}

/// Letters that become one body, by run.
struct Piece {
    glyphs: Vec<(usize, Range<usize>)>,
    /// Where a body of its own has its middle.
    middle: Option<[f64; 2]>,
    own: LetterMove,
    color: Option<Color>,
}

const STILL: LetterMove = LetterMove {
    pose: Pose {
        position: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
    },
    opacity: 1.0,
    color: None,
};

fn bodies_of(own: &Letters3d, laid: &Laid) -> Vec<Piece> {
    if own.moves.is_empty() {
        by_color(&own.text, laid)
    } else {
        by_letter(own, laid)
    }
}

fn color_of(text: &TextNode, run: &Run) -> Option<Color> {
    run.span.and_then(|span| text.spans[span].color)
}

fn by_color(text: &TextNode, laid: &Laid) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    for (index, run) in laid.runs.iter().enumerate() {
        let color = color_of(text, run);
        let glyphs = (index, 0..run.glyphs.len());
        match pieces.iter_mut().find(|piece| piece.color == color) {
            Some(piece) => piece.glyphs.push(glyphs),
            None => pieces.push(Piece {
                glyphs: vec![glyphs],
                middle: None,
                own: STILL,
                color,
            }),
        }
    }
    pieces
}

/// The parts of the text say where its letters start and end.
fn by_letter(own: &Letters3d, laid: &Laid) -> Vec<Piece> {
    let letter_at = |byte: u32| {
        let parts = &own.text.parts;
        parts.partition_point(|part| part.range.end <= byte as usize)
    };
    let mut pieces = Vec::new();
    for (index, run) in laid.runs.iter().enumerate() {
        let line = &laid.lines[run.line];
        let mut from = 0;
        for glyphs in run
            .glyphs
            .chunk_by(|a, b| letter_at(a.byte) == letter_at(b.byte))
        {
            let (first, last) = (&glyphs[0], &glyphs[glyphs.len() - 1]);
            let across = f64::from(first.x + last.x + last.advance) / 2.0;
            let own_move = own.moves.get(letter_at(first.byte));
            pieces.push(Piece {
                glyphs: vec![(index, from..from + glyphs.len())],
                middle: Some([across, line.top + line.height / 2.0]),
                own: own_move.copied().unwrap_or(STILL),
                color: color_of(&own.text, run),
            });
            from += glyphs.len();
        }
    }
    pieces
}

impl Default for LetterMove {
    fn default() -> Self {
        STILL
    }
}

impl Material {
    pub fn of(color: Color) -> Self {
        Self {
            color,
            ..Self::default()
        }
    }
}
