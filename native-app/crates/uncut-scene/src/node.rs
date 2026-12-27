//! What can be drawn: nodes in canvas pixels, with y down and angles in degrees.

use std::sync::Arc;

use crate::draw::PictureRef;
use crate::globe::Globe;
use crate::space::Space;
use crate::text::TextNode;

/// Encoded sRGB with straight alpha, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [f32; 4]);

impl Color {
    pub const TRANSPARENT: Self = Self([0.0; 4]);

    pub fn with_opacity(self, opacity: f64) -> Self {
        let [r, g, b, a] = self.0;
        Self([r, g, b, a * opacity.clamp(0.0, 1.0) as f32])
    }

    pub(crate) fn is_opaque(self) -> bool {
        self.0[3] >= 1.0
    }

    fn luma(self) -> f32 {
        let [r, g, b, _] = self.0;
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    pub fn premultiplied(self) -> [f32; 4] {
        let [r, g, b, a] = self.0;
        [r * a, g * a, b * a, a]
    }
}

/// A place from 0 to 1 and the colour there.
pub type Stop = (f32, Color);

const WHOLE: [f64; 2] = [0.0, 1.0];
/// The most stops a gradient can have.
pub const MAX_STOPS: usize = 32;

/// Gradients span the box of what they fill. Centres and radii are shares of its sides.
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Color),
    /// 0° goes up and 90° to the right. The ends touch the corners.
    Linear {
        angle: f64,
        stops: Vec<Stop>,
    },
    Radial {
        center: [f64; 2],
        radius: [f64; 2],
        stops: Vec<Stop>,
    },
    /// Turns clockwise from `angle`, where 0° is up.
    Conic {
        center: [f64; 2],
        angle: f64,
        stops: Vec<Stop>,
    },
}

impl Fill {
    /// How light it is on average, 0 to 1.
    pub(crate) fn luma(&self) -> f32 {
        match self {
            Self::Solid(color) => color.luma(),
            Self::Linear { stops, .. } | Self::Radial { stops, .. } | Self::Conic { stops, .. } => {
                let sum: f32 = stops.iter().map(|(_, color)| color.luma()).sum();
                sum / stops.len().max(1) as f32
            }
        }
    }

    pub(crate) fn is_opaque(&self) -> bool {
        match self {
            Self::Solid(color) => color.is_opaque(),
            Self::Linear { stops, .. } | Self::Radial { stops, .. } | Self::Conic { stops, .. } => {
                stops.iter().all(|(_, color)| color.is_opaque())
            }
        }
    }

    pub(crate) fn faded(&self, opacity: f64) -> Self {
        let mut fill = self.clone();
        match &mut fill {
            Self::Solid(color) => *color = color.with_opacity(opacity),
            Self::Linear { stops, .. } | Self::Radial { stops, .. } | Self::Conic { stops, .. } => {
                for (_, color) in stops {
                    *color = color.with_opacity(opacity);
                }
            }
        }
        fill
    }
}

/// How a line ends. Lines with round ends have round corners too, except around a plain rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

/// A line along the middle of an outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub fill: Fill,
    pub cap: Cap,
    /// The lengths of lines and gaps in turn. Empty for an unbroken line.
    pub dash: Vec<f64>,
}

impl Stroke {
    pub fn new(width: f64, fill: Fill) -> Self {
        Self {
            width,
            fill,
            cap: Cap::default(),
            dash: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f64,
    pub y: f64,
    /// As in CSS: twice the sigma.
    pub blur: f64,
    pub color: Color,
}

/// Light around a node: its own shape, blurred and added to what is behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// Twice the sigma, as with a shadow.
    pub blur: f64,
    /// Without one, the node's own colours.
    pub color: Option<Color>,
    pub strength: f64,
}

/// How a node's colours mix with what the same drawing shows beneath it. `Add` also adds to what is
/// under the drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Add,
    Difference,
    SoftLight,
    HardLight,
}

/// Turns a flat node about its own axes, seen from a distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt {
    /// Degrees about the axis to the right and the one down.
    pub x: f64,
    pub y: f64,
    /// How far away the viewer is, in canvas pixels.
    pub perspective: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outline {
    /// The radii from the top left corner on, clockwise.
    Rect {
        radii: [f64; 4],
    },
    Ellipse,
    /// SVG path data in the node's own pixels.
    Path(Arc<str>),
    Sector(Sector),
}

/// A piece of the circle that fills the node's box, in degrees clockwise from the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sector {
    /// The radius of the hole. Without one a filled piece reaches the middle, and a piece that is
    /// only stroked is the curve alone.
    pub inner: Option<f64>,
    pub from: f64,
    pub to: f64,
    /// Of the corners.
    pub radius: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub outline: Outline,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
    /// The share of the outline that is stroked, from where to where.
    pub trim: [f64; 2],
}

impl Shape {
    pub fn new(outline: Outline) -> Self {
        Self {
            outline,
            fill: None,
            stroke: None,
            trim: WHOLE,
        }
    }

    pub fn rounded(radius: f64) -> Self {
        Self::new(Outline::Rect { radii: [radius; 4] })
    }

    pub fn filled(self, fill: Fill) -> Self {
        Self {
            fill: Some(fill),
            ..self
        }
    }

    pub fn stroked(self, stroke: Stroke) -> Self {
        Self {
            stroke: Some(stroke),
            ..self
        }
    }
}

/// Where the children of a row or a column go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Start,
    Center,
    End,
    /// Across the direction only: as large as the row or column.
    Stretch,
    /// Along the direction only: the free space lies between the children.
    Between,
}

/// Lays its children out one after another. A child's own place counts from there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flex {
    pub children: Vec<Node>,
    pub is_column: bool,
    pub gap: f64,
    /// Top, right, bottom and left.
    pub padding: [f64; 4],
    /// Across the direction and along it.
    pub align: Place,
    pub justify: Place,
    pub wrap: bool,
    /// The share of its width that is cut off on the right.
    pub cut: f64,
    /// Drawn behind the children, as large as the whole.
    pub panel: Option<Shape>,
}

/// A program for every pixel of the node's box: `fn effect(uv, t, size) -> vec4f`, straight alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Shader {
    pub wgsl: Arc<str>,
    pub params: Vec<f32>,
    pub seconds: f64,
}

/// Dots in the node's own pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Particles {
    pub points: Arc<[[f64; 2]]>,
    pub size: f64,
    /// Taken in turn.
    pub colors: Vec<Color>,
}

/// Paper thrown into the air, falling.
#[derive(Clone, Debug, PartialEq)]
pub struct Confetti {
    /// Since the burst.
    pub seconds: f64,
    pub seed: u32,
    pub count: usize,
    /// As shares of the node's box.
    pub origin: [f64; 2],
    /// Degrees against the clock from the right, and how wide the burst is.
    pub angle: f64,
    pub spread: f64,
    /// In heights of the box per second.
    pub velocity: f64,
    /// Of a piece, in hundredths of the box's height.
    pub size: f64,
    pub colors: Vec<Color>,
}

/// How a picture sits in its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Fill,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeContent {
    Group {
        children: Vec<Node>,
        /// Cuts the children off at the node's box, with corners of this radius.
        clip: Option<f64>,
        /// Shows the children only where this node is opaque.
        mask: Option<Box<Node>>,
    },
    Flex(Box<Flex>),
    Shape(Shape),
    Text(Box<TextNode>),
    /// A picture from a file. It is decoded by whoever draws.
    Image {
        picture: PictureRef,
        fit: Fit,
        radius: f64,
        /// The point of the picture that stays in sight when it is cut, as shares of its sides.
        focus: [f64; 2],
    },
    /// The text of an SVG file, stretched to the node's box.
    Svg {
        markup: Arc<str>,
    },
    Shader(Box<Shader>),
    Particles(Particles),
    Confetti(Box<Confetti>),
    Space(Box<Space>),
    Globe(Box<Globe>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: Option<Arc<str>>,
    /// Where the anchor lies in the parent.
    pub x: f64,
    pub y: f64,
    /// Without a side, the content's own.
    pub w: Option<f64>,
    pub h: Option<f64>,
    /// The point that stays in place when the node turns or grows, as shares of its box.
    pub anchor: [f64; 2],
    pub scale: [f64; 2],
    /// Moved by this once it is placed. Unlike `x` and `y` it takes the node off whole pixels.
    pub shift: [f64; 2],
    pub rotate: f64,
    pub skew_x: f64,
    pub tilt: Option<Tilt>,
    pub opacity: f64,
    /// The sigma of a Gaussian blur.
    pub blur: f64,
    /// Blurs what the same drawing shows behind the node's box.
    pub backdrop_blur: f64,
    pub shadow: Option<Shadow>,
    pub glow: Option<Glow>,
    pub blend: Blend,
    /// The share of a row's or column's free space it takes.
    pub grow: f64,
    /// Takes its place in a row or column, but isn't seen.
    pub is_hidden: bool,
    /// Whether lines of letters and edges of boxes in it are moved to whole pixels, so that they
    /// stay sharp, as in a browser.
    pub is_on_pixels: bool,
    pub content: NodeContent,
}

impl Node {
    pub fn new(content: NodeContent) -> Self {
        Self {
            id: None,
            x: 0.0,
            y: 0.0,
            w: None,
            h: None,
            anchor: [0.0, 0.0],
            scale: [1.0, 1.0],
            shift: [0.0, 0.0],
            rotate: 0.0,
            skew_x: 0.0,
            tilt: None,
            opacity: 1.0,
            blur: 0.0,
            backdrop_blur: 0.0,
            shadow: None,
            glow: None,
            blend: Blend::Normal,
            grow: 0.0,
            is_hidden: false,
            is_on_pixels: false,
            content,
        }
    }

    /// The node with its box at these canvas pixels.
    pub fn at(self, x: f64, y: f64, w: f64, h: f64) -> Self {
        Self {
            x,
            y,
            w: Some(w),
            h: Some(h),
            ..self
        }
    }

    pub fn group(children: Vec<Self>) -> Self {
        Self::new(NodeContent::Group {
            children,
            clip: None,
            mask: None,
        })
    }

    pub fn flex(flex: Flex) -> Self {
        Self::new(NodeContent::Flex(Box::new(flex)))
    }

    pub fn shape(shape: Shape) -> Self {
        Self::new(NodeContent::Shape(shape))
    }

    pub fn sized(self, w: f64, h: f64) -> Self {
        Self {
            w: Some(w),
            h: Some(h),
            ..self
        }
    }

    pub fn rect(fill: Fill) -> Self {
        Self::shape(Shape::rounded(0.0).filled(fill))
    }
}
