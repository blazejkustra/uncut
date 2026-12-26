//! What the compositor draws: shapes, letters and pictures with their places worked out.

use std::ops::Range;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Rect, RoundedRect, RoundedRectRadii, Shape as _};

use crate::node::{Fill, Fit};
use crate::svg::Drawing;
use crate::text::Laid;

/// How far a curve may lie from the arc it stands for, in canvas pixels.
pub const CURVE_TOLERANCE: f64 = 0.02;

/// A list of nodes laid out in canvas pixels, with glyphs, paths and pictures. The same at every
/// output size.
#[derive(Debug)]
pub struct DrawList {
    /// Two lists with equal digests draw the same.
    pub digest: u64,
    /// What has to be decoded before it can be drawn. `Layer` slots count along this list.
    pub pictures: Vec<PictureRef>,
    pub commands: Vec<Command>,
    /// The box that the motion of the item moves.
    pub frame: ItemFrame,
}

/// The box of the only node of a list, else the whole canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemFrame {
    pub size: [f64; 2],
    /// From the box's own pixels to the canvas.
    pub place: Affine,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PictureRef {
    /// Project media by id, at seconds in the source.
    Media { id: String, seconds: f64 },
    /// A canonical name inside `graphics/`, or a `brand:` marker.
    File(String),
}

#[derive(Clone, Debug)]
pub enum Geometry {
    Rect(Rect),
    Rounded(Rect, [f64; 4]),
    Path(Arc<BezPath>),
}

impl Geometry {
    pub fn bounds(&self) -> Rect {
        match self {
            Self::Rect(rect) | Self::Rounded(rect, _) => *rect,
            Self::Path(path) => path.control_box(),
        }
    }

    pub fn to_path(&self) -> BezPath {
        match self {
            Self::Rect(rect) => rect.to_path(CURVE_TOLERANCE),
            Self::Rounded(rect, radii) => rounded(*rect, *radii).to_path(CURVE_TOLERANCE),
            Self::Path(path) => (**path).clone(),
        }
    }
}

fn rounded(rect: Rect, radii: [f64; 4]) -> RoundedRect {
    let most = rect.width().min(rect.height()) / 2.0;
    let [top_left, top_right, bottom_right, bottom_left] =
        radii.map(|radius| radius.clamp(0.0, most.max(0.0)));
    let radii = RoundedRectRadii::new(top_left, top_right, bottom_right, bottom_left);
    RoundedRect::from_rect(rect, radii)
}

/// A fill, and the box its gradient spans.
#[derive(Clone, Debug)]
pub struct Paint {
    pub fill: Fill,
    pub area: Rect,
}

/// Premultiplied pixels of a letter that is a picture.
#[derive(Debug)]
pub struct Bitmap {
    pub size: (u32, u32),
    /// Where it lies for a letter 1 pixel tall.
    pub place: Rect,
    pub rgba: Vec<u8>,
}

/// Letters of one run.
#[derive(Clone, Debug)]
pub struct Letters {
    pub laid: Arc<Laid>,
    pub run: usize,
    pub glyphs: Range<usize>,
}

#[derive(Clone, Debug)]
pub enum PictureSource {
    /// An entry of `DrawList::pictures`, and how it sits in its box.
    Decoded {
        index: usize,
        fit: Fit,
    },
    Bitmap(Arc<Bitmap>),
}

/// `place` leads from a command's own pixels to the canvas.
#[derive(Clone, Debug)]
pub enum Command {
    Fill {
        geometry: Geometry,
        place: Affine,
        paint: Paint,
    },
    Stroke {
        geometry: Geometry,
        place: Affine,
        paint: Paint,
        width: f64,
    },
    Letters {
        letters: Letters,
        place: Affine,
        paint: Paint,
        /// Draws a line of this width along the outlines instead of filling them.
        stroke: Option<f64>,
    },
    Picture {
        source: PictureSource,
        rect: Rect,
        radius: f64,
        place: Affine,
        opacity: f64,
    },
    Drawing {
        drawing: Arc<Drawing>,
        place: Affine,
        opacity: f64,
    },
    Clip {
        geometry: Geometry,
        place: Affine,
    },
    Unclip,
    /// Drawn on its own, then laid over the rest as one picture.
    Layer(Layer),
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub commands: Vec<Command>,
    pub opacity: f64,
    /// The sigma of a Gaussian blur in canvas pixels.
    pub blur: f64,
}

impl Command {
    /// A box around everything it draws, in canvas pixels. None for a clip.
    pub fn bounds(&self) -> Option<Rect> {
        match self {
            Self::Fill {
                geometry, place, ..
            } => Some(place.transform_rect_bbox(geometry.bounds())),
            Self::Stroke {
                geometry,
                place,
                width,
                ..
            } => {
                let reach = width / 2.0 * std::f64::consts::SQRT_2;
                let bounds = geometry.bounds().inflate(reach, reach);
                Some(place.transform_rect_bbox(bounds))
            }
            Self::Letters {
                letters,
                place,
                stroke,
                ..
            } => {
                let reach = stroke.unwrap_or(0.0);
                let ink = letters.laid.runs[letters.run].ink?;
                Some(place.transform_rect_bbox(ink.inflate(reach, reach)))
            }
            Self::Picture { rect, place, .. } => Some(place.transform_rect_bbox(*rect)),
            Self::Drawing { drawing, place, .. } => {
                let [width, height] = drawing.size();
                Some(place.transform_rect_bbox(Rect::new(0.0, 0.0, width, height)))
            }
            Self::Clip { .. } | Self::Unclip => None,
            Self::Layer(layer) => {
                let reach = 3.0 * layer.blur;
                bounds_of(&layer.commands).map(|bounds| bounds.inflate(reach, reach))
            }
        }
    }
}

pub fn bounds_of(commands: &[Command]) -> Option<Rect> {
    let bounds = commands.iter().filter_map(Command::bounds);
    bounds.reduce(|all, one| all.union(one))
}
