//! Turns nodes into a draw list: sizes, places, lines of text and parsed files.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use kurbo::{Affine, BezPath, Ellipse, Rect, Shape as _, Vec2};

use crate::boxes::Boxes;
use crate::digest::Digest;
use crate::draw::{
    CURVE_TOLERANCE, Command, DrawList, Geometry, ItemFrame, Layer, Paint, PictureRef,
    PictureSource, Piece, StrokeLine,
};
use crate::limits::Counts;
use crate::looks::{
    add_box_shadow, backdrop_of, dress, faded, is_empty, needs_layer, soft_box, tilted,
};
use crate::node::{Node, NodeContent, Outline, Shape};
use crate::on_pixels::Grid;
use crate::pieces::{confetti, particles};
use crate::shapes::{box_geometry, sector_path, trimmed};
use crate::space::Meshes;
use crate::svg::Drawing;
use crate::text::{
    Bitmaps, DrawingFonts, Fonts, Laid, LetterHeights, TextEngine, TextNode, points_in,
};

const MOST_KEPT: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{path}: {message}")]
pub struct SceneError {
    pub path: String,
    pub message: String,
}

/// Owns the font set. One per thread that resolves, because layout keeps caches.
pub struct Resolver {
    fonts: Arc<Fonts>,
    drawing_fonts: Option<DrawingFonts>,
    pub(crate) text: TextEngine,
    pub(crate) bitmaps: Bitmaps,
    paths: HashMap<Arc<str>, Arc<BezPath>>,
    pub(crate) meshes: Meshes,
    drawings: HashMap<Arc<str>, Arc<Drawing>>,
}

/// What one list gathers.
pub(crate) struct Scene {
    canvas: [f64; 2],
    pictures: Vec<PictureRef>,
    pub(crate) path: Vec<String>,
    pub(crate) grid: Grid,
    pub(crate) counts: Counts,
    pub(crate) boxes: Option<Boxes>,
}

/// How large a node is, and what was worked out to know that.
pub(crate) struct Measured {
    pub size: [f64; 2],
    pub inner: Inner,
}

pub(crate) enum Inner {
    Own,
    /// Where the children of a row or column go.
    Flex(Vec<Spot>),
    /// The text with the width that a row or column leaves it.
    Text(Box<TextNode>),
}

pub(crate) struct Spot {
    /// Of the anchor, in the pixels of the row or column.
    pub at: [f64; 2],
    pub measured: Measured,
}

impl Scene {
    pub(crate) fn of((width, height): (u32, u32)) -> Self {
        Self {
            canvas: [f64::from(width), f64::from(height)],
            pictures: Vec::new(),
            path: Vec::new(),
            grid: Grid::NONE,
            counts: Counts::default(),
            boxes: None,
        }
    }

    pub(crate) fn refuse(&self, message: impl Into<String>) -> SceneError {
        SceneError {
            path: self.path.join("."),
            message: message.into(),
        }
    }

    fn picture(&mut self, wanted: &PictureRef) -> Result<usize, SceneError> {
        let known = self.pictures.iter().position(|picture| picture == wanted);
        if let Some(known) = known {
            return Ok(known);
        }
        self.pictures.push(wanted.clone());
        let is_media = |picture: &&PictureRef| matches!(picture, PictureRef::Media { .. });
        let footage = self.pictures.iter().filter(is_media).count();
        self.check_pictures(self.pictures.len(), footage)?;
        Ok(self.pictures.len() - 1)
    }
}

impl Resolver {
    pub fn new(fonts: Arc<Fonts>) -> Self {
        Self {
            text: TextEngine::new(&fonts),
            fonts,
            drawing_fonts: None,
            bitmaps: Bitmaps::default(),
            paths: HashMap::new(),
            meshes: Meshes::default(),
            drawings: HashMap::new(),
        }
    }

    /// The lines of a text, as `resolve` places them.
    pub fn lay_out(&mut self, text: &TextNode) -> Arc<Laid> {
        self.text.lay_out(text)
    }

    pub fn letter_heights(&mut self, text: &TextNode) -> LetterHeights {
        self.text.heights(text)
    }

    /// Points spread evenly inside the letters, from the middle of the text's box.
    pub fn points_in(&mut self, text: &TextNode, count: usize, seed: u32) -> Vec<[f64; 2]> {
        points_in(&self.text.lay_out(text), count, seed)
    }

    /// Of an SVG file's text.
    pub fn drawing_size(&mut self, markup: &Arc<str>) -> Result<[f64; 2], String> {
        Ok(self.parsed(markup)?.size())
    }

    pub fn fonts(&self) -> &Arc<Fonts> {
        &self.fonts
    }

    /// Refuses with the path of the node and field.
    pub fn resolve(
        &mut self,
        nodes: &[Node],
        canvas: (u32, u32),
    ) -> Result<Arc<DrawList>, SceneError> {
        let mut scene = Scene::of(canvas);
        let canvas = scene.canvas;
        let mut commands = Vec::new();
        self.add_all(nodes, Affine::IDENTITY, &mut scene, &mut commands)?;
        let frame = match nodes {
            [only] => {
                let size = self.measure(only, &mut scene)?.size;
                ItemFrame {
                    size,
                    place: place_of(only, [only.x, only.y], size),
                }
            }
            _ => ItemFrame {
                size: canvas,
                place: Affine::IDENTITY,
            },
        };
        let mut hasher = DefaultHasher::new();
        nodes.digest(&mut hasher);
        canvas.digest(&mut hasher);
        self.fonts.digest().hash(&mut hasher);
        Ok(Arc::new(DrawList {
            digest: hasher.finish(),
            pictures: scene.pictures,
            commands,
            frame,
        }))
    }

    pub(crate) fn add_all(
        &mut self,
        nodes: &[Node],
        parent: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        for (index, node) in nodes.iter().enumerate() {
            scene.path.push(name_of(node, index));
            self.add(node, parent, scene, out)?;
            scene.path.pop();
        }
        Ok(())
    }

    fn add(
        &mut self,
        node: &Node,
        parent: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        scene.enter(node)?;
        if is_seen(node) {
            let measured = self.measure(node, scene)?;
            self.put(node, [node.x, node.y], &measured, parent, scene, out)?;
        }
        scene.leave();
        Ok(())
    }

    /// The node with its anchor at a place in its parent.
    pub(crate) fn put(
        &mut self,
        node: &Node,
        at: [f64; 2],
        measured: &Measured,
        parent: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        let place = parent * place_of(node, at, measured.size);
        let around = scene.grid;
        let (grid, place) = around.within(node, at, measured.size, parent, place);
        scene.grid = grid;
        let begun = scene.begin_box(node, parent);
        let from = out.len();
        let done = self.draw(node, measured, place, scene, out);
        scene.end_box(begun, &out[from..]);
        scene.grid = around;
        done
    }

    fn draw(
        &mut self,
        node: &Node,
        measured: &Measured,
        place: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        let size = measured.size;
        if node.blur > 0.0
            && let Some(soft) = soft_box(node, size, place)
        {
            out.push(soft);
            return Ok(());
        }
        let flat = if node.tilt.is_some() {
            Affine::IDENTITY
        } else {
            place
        };
        let within = scene.boxes_so_far();
        let mut commands = Vec::new();
        let has_box_shadow = add_box_shadow(node, size, flat, &mut commands);
        self.add_content(node, measured, flat, scene, &mut commands)?;
        if !needs_layer(node, has_box_shadow) {
            out.extend(faded(commands, node.opacity));
            return Ok(());
        }
        if is_empty(&commands) {
            return Ok(());
        }
        let mut layer = Layer {
            opacity: node.opacity.min(1.0),
            blend: node.blend,
            backdrop: backdrop_of(node, size, place),
            tilt: node
                .tilt
                .map(|tilt| tilted(&tilt, node.anchor, size).then(place)),
            ..Layer::of(commands)
        };
        if let Some(tilt) = &layer.tilt {
            scene.tilt_boxes(within, tilt, place);
        }
        if layer.tilt.is_some() && layer.backdrop.is_some() {
            return Err(scene.refuse("a node that is tilted can't have backdropBlur"));
        }
        if layer.backdrop.is_some() {
            scene.count_blur()?;
        }
        if let NodeContent::Group {
            mask: Some(mask), ..
        } = &node.content
        {
            let mut shown = Vec::new();
            scene.path.push("mask".to_owned());
            self.add(mask, flat, scene, &mut shown)?;
            scene.path.pop();
            layer.mask = Some(shown);
        }
        dress(node, &mut layer, flat, has_box_shadow, scene)?;
        scene.count_layer()?;
        out.push(Command::Layer(Box::new(layer)));
        Ok(())
    }

    pub(crate) fn measure(
        &mut self,
        node: &Node,
        scene: &mut Scene,
    ) -> Result<Measured, SceneError> {
        let own = |size| Measured {
            size,
            inner: Inner::Own,
        };
        let natural = match &node.content {
            NodeContent::Flex(_) => return self.measure_flex(node, scene),
            NodeContent::Text(text) => {
                scene.check_letters(&text.text, text.style.size)?;
                return Ok(own(self.text.lay_out(text).size));
            }
            NodeContent::Svg { markup } => {
                let [width, height] = self.drawing(markup, scene)?.size();
                return Ok(own(match (node.w, node.h) {
                    (Some(w), Some(h)) => [w, h],
                    (Some(w), None) => [w, w * height / width],
                    (None, Some(h)) => [h * width / height, h],
                    (None, None) => [width, height],
                }));
            }
            NodeContent::Image { .. }
            | NodeContent::Shader(_)
            | NodeContent::Particles(_)
            | NodeContent::Confetti(_)
            | NodeContent::Space(_) => scene.canvas,
            NodeContent::Globe(globe) => [2.0 * globe.radius; 2],
            NodeContent::Group { .. } | NodeContent::Shape(_) => [0.0, 0.0],
        };
        Ok(own([
            node.w.unwrap_or(natural[0]),
            node.h.unwrap_or(natural[1]),
        ]))
    }

    fn add_content(
        &mut self,
        node: &Node,
        measured: &Measured,
        place: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        let size = measured.size;
        let own = Rect::new(0.0, 0.0, size[0], size[1]);
        let edge = match &node.content {
            NodeContent::Shape(shape) => half_a_line(shape),
            _ => 0.0,
        };
        let area = scene.grid.edges(own.inflate(edge, edge), place);
        let area = area.inflate(-edge, -edge);
        match &node.content {
            NodeContent::Group { children, clip, .. } => {
                let Some(radius) = clip else {
                    return self.add_all(children, place, scene, out);
                };
                let geometry = box_geometry(area, [*radius; 4]);
                out.push(Command::Clip { geometry, place });
                self.add_all(children, place, scene, out)?;
                out.push(Command::Unclip);
            }
            NodeContent::Flex(flex) => {
                let is_cut = flex.cut > 0.0;
                if is_cut {
                    let shown = size[0] * (1.0 - flex.cut).max(0.0);
                    let shown = Rect::new(0.0, 0.0, shown, size[1]);
                    let geometry = Geometry::Rect(scene.grid.edges(shown, place));
                    out.push(Command::Clip { geometry, place });
                }
                if let Some(panel) = &flex.panel {
                    self.add_shape(panel, area, place, scene, out)?;
                }
                if let Inner::Flex(spots) = &measured.inner {
                    self.add_spots(&flex.children, spots, place, scene, out)?;
                }
                if is_cut {
                    out.push(Command::Unclip);
                }
            }
            NodeContent::Shape(shape) => self.add_shape(shape, area, place, scene, out)?,
            NodeContent::Text(text) => {
                let text = match &measured.inner {
                    Inner::Text(fitted) => fitted,
                    _ => text,
                };
                scene.count_primitives(text.text.len())?;
                self.add_text(text, place, scene.grid, out);
            }
            NodeContent::Image {
                picture,
                fit,
                radius,
                focus,
            } => out.push(Command::Picture {
                source: PictureSource::Decoded {
                    index: scene.picture(picture)?,
                    fit: *fit,
                    focus: *focus,
                },
                rect: area,
                radius: *radius,
                place,
                opacity: 1.0,
            }),
            NodeContent::Svg { markup } => {
                let drawing = self.drawing(markup, scene)?;
                let [width, height] = drawing.size();
                let area = scene.grid.corner(own, place);
                let stretch = Affine::translate(area.origin().to_vec2())
                    * Affine::scale_non_uniform(area.width() / width, area.height() / height);
                out.push(Command::Drawing {
                    drawing,
                    place: place * stretch,
                    opacity: 1.0,
                });
            }
            NodeContent::Shader(shader) => out.push(Command::Shader {
                shader: Arc::new((**shader).clone()),
                size,
                place,
                opacity: 1.0,
            }),
            NodeContent::Particles(node) => {
                scene.count_pieces(node.points.len())?;
                push_pieces(particles(node), place, out);
            }
            NodeContent::Confetti(node) => {
                scene.count_pieces(node.count)?;
                push_pieces(confetti(node, size), place, out);
            }
            NodeContent::Space(space) if !size.contains(&0.0) => {
                out.push(Command::Space {
                    space: Arc::new(self.space(space, scene)?),
                    size,
                    place,
                    opacity: 1.0,
                });
            }
            NodeContent::Space(_) => {}
            NodeContent::Globe(globe) => {
                scene.count_pieces(globe.dots / 4)?;
                let middle = own.center().to_vec2();
                out.extend(globe.commands(place * Affine::translate(middle)));
            }
        }
        Ok(())
    }

    fn add_spots(
        &mut self,
        children: &[Node],
        spots: &[Spot],
        place: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        for (index, (child, spot)) in children.iter().zip(spots).enumerate() {
            scene.path.push(name_of(child, index));
            scene.enter(child)?;
            if is_seen(child) {
                self.put(child, spot.at, &spot.measured, place, scene, out)?;
            }
            scene.leave();
            scene.path.pop();
        }
        Ok(())
    }

    fn add_shape(
        &mut self,
        shape: &Shape,
        area: Rect,
        place: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        let is_curve = shape.fill.is_none();
        let geometry = match &shape.outline {
            Outline::Rect { radii } => box_geometry(area, *radii),
            Outline::Ellipse => {
                let path = Ellipse::from_rect(area).to_path(CURVE_TOLERANCE);
                Geometry::Path(Arc::new(path))
            }
            Outline::Path(data) => Geometry::Path(self.path(data, scene)?),
            Outline::Sector(sector) => {
                let path = sector_path(sector, area, is_curve && sector.inner.is_none());
                Geometry::Path(Arc::new(path))
            }
        };
        let area = match &shape.outline {
            Outline::Path(_) => geometry.bounds(),
            _ => area,
        };
        if area.width() <= 0.0 && area.height() <= 0.0 {
            return Ok(());
        }
        if let Geometry::Path(path) = &geometry {
            scene.count_primitives(path.elements().len())?;
        }
        if let Some(fill) = &shape.fill {
            scene.check_fill(fill)?;
            out.push(Command::Fill {
                geometry: geometry.clone(),
                place,
                paint: Paint {
                    fill: fill.clone(),
                    area,
                },
            });
        }
        let [from, to] = shape.trim;
        let is_stroked = to > from && to > 0.0 && from < 1.0;
        if let Some(stroke) = shape.stroke.as_ref().filter(|_| is_stroked) {
            scene.check_stroke(stroke)?;
            if stroke.width <= 0.0 {
                return Ok(());
            }
            let geometry = if from > 0.0 || to < 1.0 {
                Geometry::Path(Arc::new(trimmed(&geometry.to_path(), shape.trim)))
            } else {
                geometry
            };
            let has_gaps = stroke.dash.iter().any(|length| *length > 0.0);
            if has_gaps {
                scene.check_repeats(&stroke.dash, geometry.to_path().perimeter(1.0))?;
            }
            out.push(Command::Stroke {
                geometry,
                place,
                paint: Paint {
                    fill: stroke.fill.clone(),
                    area,
                },
                line: StrokeLine {
                    width: stroke.width,
                    cap: stroke.cap,
                    dash: if has_gaps {
                        stroke.dash.clone()
                    } else {
                        Vec::new()
                    },
                },
            });
        }
        Ok(())
    }

    pub(crate) fn path(
        &mut self,
        data: &Arc<str>,
        scene: &Scene,
    ) -> Result<Arc<BezPath>, SceneError> {
        if let Some(path) = self.paths.get(data) {
            return Ok(Arc::clone(path));
        }
        scene.check_path(data)?;
        let path = BezPath::from_svg(data)
            .map_err(|error| scene.refuse(format!("the path can't be read: {error}")))?;
        scene.check_segments(&path)?;
        let path = Arc::new(path);
        keep(&mut self.paths, data, &path);
        Ok(path)
    }

    fn drawing(&mut self, markup: &Arc<str>, scene: &Scene) -> Result<Arc<Drawing>, SceneError> {
        self.parsed(markup).map_err(|message| scene.refuse(message))
    }

    fn parsed(&mut self, markup: &Arc<str>) -> Result<Arc<Drawing>, String> {
        if let Some(drawing) = self.drawings.get(markup) {
            return Ok(Arc::clone(drawing));
        }
        let fonts = &self.fonts;
        let fonts = self
            .drawing_fonts
            .get_or_insert_with(|| DrawingFonts::new(fonts));
        let drawing = Arc::new(Drawing::parse(markup, fonts)?);
        keep(&mut self.drawings, markup, &drawing);
        Ok(drawing)
    }
}

fn keep<T>(kept: &mut HashMap<Arc<str>, Arc<T>>, key: &Arc<str>, value: &Arc<T>) {
    if kept.len() >= MOST_KEPT {
        kept.clear();
    }
    kept.insert(Arc::clone(key), Arc::clone(value));
}

/// How far a shape's line reaches beyond its box.
fn half_a_line(shape: &Shape) -> f64 {
    shape.stroke.as_ref().map_or(0.0, |line| line.width / 2.0)
}

fn name_of(node: &Node, index: usize) -> String {
    node.id
        .as_deref()
        .map_or_else(|| index.to_string(), str::to_owned)
}

fn is_seen(node: &Node) -> bool {
    !node.is_hidden && node.opacity > 0.0 && !node.scale.contains(&0.0)
}

fn push_pieces(pieces: Vec<Piece>, place: Affine, out: &mut Vec<Command>) {
    if !pieces.is_empty() {
        out.push(Command::Pieces {
            pieces: pieces.into(),
            place,
            opacity: 1.0,
        });
    }
}

/// From the node's own pixels to its parent's, with its anchor `at` this place.
fn place_of(node: &Node, at: [f64; 2], size: [f64; 2]) -> Affine {
    let pivot = Vec2::new(node.anchor[0] * size[0], node.anchor[1] * size[1]);
    let lean = if node.skew_x == 0.0 {
        Affine::IDENTITY
    } else {
        Affine::skew(-libm::tan(node.skew_x.to_radians()), 0.0)
    };
    Affine::translate((at[0] + node.shift[0], at[1] + node.shift[1]))
        * turn(node.rotate)
        * lean
        * Affine::scale_non_uniform(node.scale[0], node.scale[1])
        * Affine::translate(-pivot)
}

/// Degrees clockwise, with the same bits on every system.
pub fn turn(degrees: f64) -> Affine {
    if degrees == 0.0 {
        return Affine::IDENTITY;
    }
    let (sin, cos) = libm::sincos(degrees.to_radians());
    Affine::new([cos, sin, -sin, cos, 0.0, 0.0])
}

/// How much larger a place makes things, in both directions together.
pub fn scale_of(place: Affine) -> f64 {
    place.determinant().abs().sqrt()
}
