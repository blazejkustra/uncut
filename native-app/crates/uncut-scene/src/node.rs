//! What can be drawn: nodes in canvas pixels, with y down and angles in degrees.

use std::sync::Arc;

use crate::draw::PictureRef;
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

/// A line along the middle of an outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub fill: Fill,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f64,
    pub y: f64,
    /// As in CSS: twice the sigma.
    pub blur: f64,
    pub color: Color,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub outline: Outline,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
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
    },
    Shape(Shape),
    Text(Box<TextNode>),
    /// A picture from a file. It is decoded by whoever draws.
    Image {
        picture: PictureRef,
        fit: Fit,
        radius: f64,
    },
    /// The text of an SVG file, stretched to the node's box.
    Svg {
        markup: Arc<str>,
    },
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
    pub rotate: f64,
    pub opacity: f64,
    /// The sigma of a Gaussian blur.
    pub blur: f64,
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
            rotate: 0.0,
            opacity: 1.0,
            blur: 0.0,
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
        })
    }

    pub fn rect(fill: Fill) -> Self {
        Self::new(NodeContent::Shape(Shape {
            outline: Outline::Rect { radii: [0.0; 4] },
            fill: Some(fill),
            stroke: None,
        }))
    }
}
