//! What the compositor draws: shapes, letters and pictures with their places worked out.

use std::ops::Range;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Point, Rect, RoundedRect, RoundedRectRadii, Shape as _, Vec2};

use crate::node::{Blend, Cap, Color, Fill, Fit, Shader};
use crate::space::SpaceDrawing;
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
    /// Whether each letter stands on a quarter of a canvas pixel, as in a browser.
    pub is_on_quarters: bool,
}

#[derive(Clone, Debug)]
pub enum PictureSource {
    /// An entry of `DrawList::pictures`, and how it sits in its box.
    Decoded {
        index: usize,
        fit: Fit,
        /// The point of the picture that stays in sight when it is cut.
        focus: [f64; 2],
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
        line: StrokeLine,
    },
    /// A rounded rectangle of one colour with a Gaussian blur, such as the shadow of a box.
    Soft {
        rect: Rect,
        radius: f64,
        sigma: f64,
        color: Color,
        place: Affine,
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
    Shader {
        shader: Arc<Shader>,
        size: [f64; 2],
        place: Affine,
        opacity: f64,
    },
    Pieces {
        pieces: Arc<[Piece]>,
        place: Affine,
        opacity: f64,
    },
    /// Solids seen through a box of this size.
    Space {
        space: Arc<SpaceDrawing>,
        size: [f64; 2],
        place: Affine,
        opacity: f64,
    },
    Clip {
        geometry: Geometry,
        place: Affine,
    },
    Unclip,
    /// Drawn on its own, then laid over the rest as one picture.
    Layer(Box<Layer>),
}

/// How a line is drawn along a geometry.
#[derive(Clone, Debug)]
pub struct StrokeLine {
    pub width: f64,
    pub cap: Cap,
    pub dash: Vec<f64>,
}

/// A small sheet of paper or a dot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// From the square from -0.5 to 0.5 to the pixels of its command.
    pub place: Affine,
    /// Straight alpha.
    pub color: Color,
    pub is_round: bool,
}

/// Beyond this many sigmas nothing is left of a blur.
pub const BLUR_REACH: f64 = 3.0;

/// Commands that become one picture. Then, in this order, the mask cuts it, it is blurred, its shadow
/// and glow go behind it, it is tilted, and it fades and mixes with what is there.
#[derive(Clone, Debug)]
pub struct Layer {
    pub commands: Vec<Command>,
    pub mask: Option<Vec<Command>>,
    /// The sigma of a Gaussian blur, in the pixels of the commands.
    pub blur: f64,
    pub shadow: Option<Shade>,
    pub glow: Option<Light>,
    pub tilt: Option<Homography>,
    pub backdrop: Option<Backdrop>,
    pub opacity: f64,
    pub blend: Blend,
}

/// A shadow in the pixels of a layer's commands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub shift: Vec2,
    pub sigma: f64,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub sigma: f64,
    pub color: Option<Color>,
    pub strength: f64,
}

/// What a layer shows blurred of what is behind it, in this shape.
#[derive(Clone, Debug)]
pub struct Backdrop {
    pub sigma: f64,
    pub geometry: Geometry,
    pub place: Affine,
}

/// Leads from flat pixels to those seen in depth: columns of what x, y and 1 add to x, y and the
/// divisor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography(pub [[f64; 3]; 3]);

impl Homography {
    /// None for a point at or behind the viewer.
    pub fn apply(&self, point: Point) -> Option<Point> {
        let [x, y, w] = self.carry(point);
        (w > NEAREST).then(|| Point::new(x / w, y / w))
    }

    fn carry(&self, point: Point) -> [f64; 3] {
        let [a, b, c] = self.0;
        [0, 1, 2].map(|row| a[row] * point.x + b[row] * point.y + c[row])
    }

    /// The tilt, seen through a further place.
    pub fn then(&self, place: Affine) -> Self {
        let [a, b, c, d, e, f] = place.as_coeffs();
        Self(
            self.0
                .map(|[x, y, w]| [a * x + c * y + e * w, b * x + d * y + f * w, w]),
        )
    }

    /// The tilt of what was scaled up by this factor before.
    pub fn of_scaled(&self, scale: f64) -> Self {
        let [x, y, shift] = self.0;
        let shrunk = |way: [f64; 3]| way.map(|part| part / scale);
        Self([shrunk(x), shrunk(y), shift])
    }

    /// The box around what becomes of a rectangle, everything when a part of it is behind the viewer.
    pub fn bounds(&self, rect: Rect) -> Rect {
        let corners = corners_of(rect).map(|corner| self.apply(corner));
        let [Some(a), Some(b), Some(c), Some(d)] = corners else {
            return EVERYWHERE;
        };
        Rect::from_points(a, b).union(Rect::from_points(c, d))
    }

    /// How much longer a short step gets at this point, in the direction where it grows most.
    pub fn growth_at(&self, point: Point) -> f64 {
        let Some(here) = self.apply(point) else {
            return 0.0;
        };
        let steps = [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)];
        let ends = steps.map(|step| self.apply(point + step));
        let lengths = ends.map(|end| end.map_or(0.0, |end| (end - here).hypot()));
        lengths[0].max(lengths[1])
    }

    pub fn inverse(&self) -> Option<Self> {
        let [[a, d, g], [b, e, h], [c, f, i]] = self.0;
        let minors = [
            [e * i - f * h, f * g - d * i, d * h - e * g],
            [c * h - b * i, a * i - c * g, b * g - a * h],
            [b * f - c * e, c * d - a * f, a * e - b * d],
        ];
        let determinant = a * minors[0][0] + b * minors[0][1] + c * minors[0][2];
        (determinant != 0.0).then(|| Self(minors.map(|row| row.map(|value| value / determinant))))
    }
}

/// The smallest divisor of a point in sight.
const NEAREST: f64 = 0.05;
const EVERYWHERE: Rect = Rect::new(-1e5, -1e5, 1e5, 1e5);

pub fn corners_of(rect: Rect) -> [Point; 4] {
    [
        (rect.x0, rect.y0),
        (rect.x1, rect.y0),
        (rect.x1, rect.y1),
        (rect.x0, rect.y1),
    ]
    .map(|(x, y)| Point::new(x, y))
}

impl Layer {
    pub fn of(commands: Vec<Command>) -> Self {
        Self {
            commands,
            mask: None,
            blur: 0.0,
            shadow: None,
            glow: None,
            tilt: None,
            backdrop: None,
            opacity: 1.0,
            blend: Blend::Normal,
        }
    }

    /// How far the blur, the shadow and the glow reach beyond the commands.
    pub fn reach(&self) -> f64 {
        let shadow = self.shadow.map_or(0.0, |shadow| {
            BLUR_REACH * shadow.sigma + shadow.shift.x.abs().max(shadow.shift.y.abs())
        });
        let glow = self.glow.map_or(0.0, |glow| BLUR_REACH * glow.sigma);
        BLUR_REACH * self.blur + shadow.max(glow)
    }

    /// The box around what is painted before it is tilted.
    pub fn flat_bounds(&self) -> Option<Rect> {
        let mut bounds = bounds_of(&self.commands)?;
        if let Some(mask) = &self.mask {
            bounds = overlap(bounds, bounds_of(mask)?)?;
        }
        let reach = self.reach();
        Some(bounds.inflate(reach, reach))
    }

    fn bounds(&self) -> Option<Rect> {
        let own = self.flat_bounds().map(|bounds| match &self.tilt {
            Some(tilt) => tilt.bounds(bounds),
            None => bounds,
        });
        let behind = self.backdrop.as_ref();
        let behind =
            behind.map(|behind| behind.place.transform_rect_bbox(behind.geometry.bounds()));
        match (own, behind) {
            (Some(own), Some(behind)) => Some(own.union(behind)),
            (own, behind) => own.or(behind),
        }
    }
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
                line,
                ..
            } => {
                let reach = line.width / 2.0 * std::f64::consts::SQRT_2;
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
            Self::Soft {
                rect, sigma, place, ..
            } => {
                let reach = BLUR_REACH * sigma;
                Some(place.transform_rect_bbox(rect.inflate(reach, reach)))
            }
            Self::Shader { size, place, .. } => {
                Some(place.transform_rect_bbox(Rect::new(0.0, 0.0, size[0], size[1])))
            }
            Self::Pieces { pieces, place, .. } => {
                let square = Rect::new(-0.5, -0.5, 0.5, 0.5);
                let boxes = pieces
                    .iter()
                    .map(|piece| piece.place.transform_rect_bbox(square));
                let around = boxes.reduce(|all, one| all.union(one))?;
                Some(place.transform_rect_bbox(around))
            }
            Self::Space {
                space, size, place, ..
            } => Some(place.transform_rect_bbox(space.seen(*size)?)),
            Self::Clip { .. } | Self::Unclip => None,
            Self::Layer(layer) => layer.bounds(),
        }
    }
}

/// The box around everything the commands show, clips counted.
pub fn bounds_of(commands: &[Command]) -> Option<Rect> {
    let mut all: Option<Rect> = None;
    let mut clips: Vec<Rect> = Vec::new();
    for command in commands {
        match command {
            Command::Clip { geometry, place } => {
                let own = place.transform_rect_bbox(geometry.bounds());
                let within = clips.last().map(|around| overlap(own, *around));
                clips.push(within.map_or(own, Option::unwrap_or_default));
            }
            Command::Unclip => {
                clips.pop();
            }
            _ => {
                let seen = command.bounds().and_then(|bounds| match clips.last() {
                    Some(clip) => overlap(bounds, *clip),
                    None => Some(bounds),
                });
                all = match (all, seen) {
                    (Some(all), Some(seen)) => Some(all.union(seen)),
                    (all, seen) => all.or(seen),
                };
            }
        }
    }
    all
}

/// None when the two don't touch.
pub(crate) fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let both = a.intersect(b);
    let touch = a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1;
    touch.then_some(both)
}
