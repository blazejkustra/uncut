//! Turns nodes into a draw list: sizes, places, lines of text and parsed files.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use kurbo::{Affine, BezPath, Ellipse, Rect, Shape as _, Vec2};

use crate::digest::Digest;
use crate::draw::{
    CURVE_TOLERANCE, Command, DrawList, Geometry, ItemFrame, Layer, Paint, PictureRef,
    PictureSource,
};
use crate::node::{Fill, MAX_STOPS, Node, NodeContent, Outline, Shape};
use crate::svg::Drawing;
use crate::text::{Bitmaps, DrawingFonts, Fonts, Laid, TextEngine, TextNode};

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
    drawings: HashMap<Arc<str>, Arc<Drawing>>,
}

/// What one list gathers.
pub(crate) struct Scene {
    canvas: [f64; 2],
    pictures: Vec<PictureRef>,
    path: Vec<String>,
}

impl Scene {
    pub(crate) fn refuse(&self, message: impl Into<String>) -> SceneError {
        SceneError {
            path: self.path.join("."),
            message: message.into(),
        }
    }

    fn picture(&mut self, wanted: &PictureRef) -> usize {
        let known = self.pictures.iter().position(|picture| picture == wanted);
        known.unwrap_or_else(|| {
            self.pictures.push(wanted.clone());
            self.pictures.len() - 1
        })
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
            drawings: HashMap::new(),
        }
    }

    /// The lines of a text, as `resolve` places them.
    pub fn lay_out(&mut self, text: &TextNode) -> Arc<Laid> {
        self.text.lay_out(text)
    }

    /// Refuses with the path of the node and field.
    pub fn resolve(
        &mut self,
        nodes: &[Node],
        canvas: (u32, u32),
    ) -> Result<Arc<DrawList>, SceneError> {
        let canvas = [f64::from(canvas.0), f64::from(canvas.1)];
        let mut scene = Scene {
            canvas,
            pictures: Vec::new(),
            path: Vec::new(),
        };
        let mut commands = Vec::new();
        self.add_all(nodes, Affine::IDENTITY, &mut scene, &mut commands)?;
        let frame = match nodes {
            [only] => {
                let size = self.size_of(only, &mut scene)?;
                ItemFrame {
                    size,
                    place: place_of(only, size),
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

    fn add_all(
        &mut self,
        nodes: &[Node],
        parent: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        for (index, node) in nodes.iter().enumerate() {
            let name = node.id.as_deref().map(str::to_owned);
            scene.path.push(name.unwrap_or_else(|| index.to_string()));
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
        if !is_finite(node) {
            return Err(scene.refuse("every number has to be finite"));
        }
        if node.opacity <= 0.0 || node.scale.contains(&0.0) {
            return Ok(());
        }
        let size = self.size_of(node, scene)?;
        let place = parent * place_of(node, size);
        let mut commands = Vec::new();
        self.add_content(node, size, place, scene, &mut commands)?;
        out.extend(together(
            commands,
            node.opacity,
            node.blur * scale_of(place),
        ));
        Ok(())
    }

    fn size_of(&mut self, node: &Node, scene: &mut Scene) -> Result<[f64; 2], SceneError> {
        let natural = match &node.content {
            NodeContent::Text(text) => return Ok(self.text.lay_out(text).size),
            NodeContent::Svg { markup } => {
                let [width, height] = self.drawing(markup, scene)?.size();
                return Ok(match (node.w, node.h) {
                    (Some(w), Some(h)) => [w, h],
                    (Some(w), None) => [w, w * height / width],
                    (None, Some(h)) => [h * width / height, h],
                    (None, None) => [width, height],
                });
            }
            NodeContent::Image { .. } => scene.canvas,
            NodeContent::Group { .. } | NodeContent::Shape(_) => [0.0, 0.0],
        };
        Ok([node.w.unwrap_or(natural[0]), node.h.unwrap_or(natural[1])])
    }

    fn add_content(
        &mut self,
        node: &Node,
        size: [f64; 2],
        place: Affine,
        scene: &mut Scene,
        out: &mut Vec<Command>,
    ) -> Result<(), SceneError> {
        let area = Rect::new(0.0, 0.0, size[0], size[1]);
        match &node.content {
            NodeContent::Group { children, clip } => {
                let Some(radius) = clip else {
                    return self.add_all(children, place, scene, out);
                };
                let geometry = box_geometry(area, [*radius; 4]);
                out.push(Command::Clip { geometry, place });
                self.add_all(children, place, scene, out)?;
                out.push(Command::Unclip);
            }
            NodeContent::Shape(shape) => self.add_shape(shape, area, place, scene, out)?,
            NodeContent::Text(text) => self.add_text(text, place, out),
            NodeContent::Image {
                picture,
                fit,
                radius,
            } => out.push(Command::Picture {
                source: PictureSource::Decoded {
                    index: scene.picture(picture),
                    fit: *fit,
                },
                rect: area,
                radius: *radius,
                place,
                opacity: 1.0,
            }),
            NodeContent::Svg { markup } => {
                let drawing = self.drawing(markup, scene)?;
                let [width, height] = drawing.size();
                let stretch = Affine::scale_non_uniform(size[0] / width, size[1] / height);
                out.push(Command::Drawing {
                    drawing,
                    place: place * stretch,
                    opacity: 1.0,
                });
            }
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
        let geometry = match &shape.outline {
            Outline::Rect { radii } => box_geometry(area, *radii),
            Outline::Ellipse => {
                let path = Ellipse::from_rect(area).to_path(CURVE_TOLERANCE);
                Geometry::Path(Arc::new(path))
            }
            Outline::Path(data) => Geometry::Path(self.path(data, scene)?),
        };
        let area = geometry.bounds();
        if let Some(fill) = &shape.fill {
            check_stops(fill, scene)?;
            out.push(Command::Fill {
                geometry: geometry.clone(),
                place,
                paint: Paint {
                    fill: fill.clone(),
                    area,
                },
            });
        }
        if let Some(stroke) = shape.stroke.as_ref().filter(|stroke| stroke.width > 0.0) {
            check_stops(&stroke.fill, scene)?;
            out.push(Command::Stroke {
                geometry,
                place,
                paint: Paint {
                    fill: stroke.fill.clone(),
                    area,
                },
                width: stroke.width,
            });
        }
        Ok(())
    }

    fn path(&mut self, data: &Arc<str>, scene: &Scene) -> Result<Arc<BezPath>, SceneError> {
        if let Some(path) = self.paths.get(data) {
            return Ok(Arc::clone(path));
        }
        let path = BezPath::from_svg(data)
            .map_err(|error| scene.refuse(format!("the path can't be read: {error}")))?;
        let path = Arc::new(path);
        keep(&mut self.paths, data, &path);
        Ok(path)
    }

    fn drawing(&mut self, markup: &Arc<str>, scene: &Scene) -> Result<Arc<Drawing>, SceneError> {
        if let Some(drawing) = self.drawings.get(markup) {
            return Ok(Arc::clone(drawing));
        }
        let fonts = &self.fonts;
        let fonts = self
            .drawing_fonts
            .get_or_insert_with(|| DrawingFonts::new(fonts));
        let drawing = Drawing::parse(markup, fonts).map_err(|message| scene.refuse(message))?;
        let drawing = Arc::new(drawing);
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

fn is_finite(node: &Node) -> bool {
    let sides = [node.w.unwrap_or(0.0), node.h.unwrap_or(0.0)];
    let rest = [node.x, node.y, node.rotate, node.opacity, node.blur];
    let numbers = rest.iter().chain(&sides).chain(&node.anchor);
    numbers.chain(&node.scale).all(|number| number.is_finite())
}

fn check_stops(fill: &Fill, scene: &Scene) -> Result<(), SceneError> {
    let (Fill::Linear { stops, .. } | Fill::Radial { stops, .. } | Fill::Conic { stops, .. }) =
        fill
    else {
        return Ok(());
    };
    if (1..=MAX_STOPS).contains(&stops.len()) {
        return Ok(());
    }
    let count = stops.len();
    Err(scene.refuse(format!(
        "a gradient has 1 to {MAX_STOPS} stops, not {count}"
    )))
}

fn box_geometry(area: Rect, radii: [f64; 4]) -> Geometry {
    if radii.iter().all(|radius| *radius <= 0.0) {
        Geometry::Rect(area)
    } else {
        Geometry::Rounded(area, radii)
    }
}

/// From the node's own pixels to its parent's.
fn place_of(node: &Node, size: [f64; 2]) -> Affine {
    let pivot = Vec2::new(node.anchor[0] * size[0], node.anchor[1] * size[1]);
    Affine::translate((node.x, node.y))
        * turn(node.rotate)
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

/// Commands that fade and blur as one.
pub(crate) fn together(mut commands: Vec<Command>, opacity: f64, blur: f64) -> Vec<Command> {
    if opacity >= 1.0 && blur <= 0.0 || commands.is_empty() {
        return commands;
    }
    if blur <= 0.0
        && let [only] = commands.as_mut_slice()
        && fade(only, opacity)
    {
        return commands;
    }
    vec![Command::Layer(Layer {
        commands,
        opacity,
        blur,
    })]
}

/// False for a command that can't fade on its own.
fn fade(command: &mut Command, by: f64) -> bool {
    match command {
        Command::Fill { paint, .. } | Command::Stroke { paint, .. } => {
            paint.fill = paint.fill.faded(by);
        }
        // Letters that overlap would show through each other.
        Command::Letters { .. } | Command::Clip { .. } | Command::Unclip => return false,
        Command::Picture { opacity, .. } | Command::Drawing { opacity, .. } => *opacity *= by,
        Command::Layer(layer) => layer.opacity *= by,
    }
    true
}
