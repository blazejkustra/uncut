//! What is drawn beside footage: nodes, the lines of their texts, and the flat list of commands that
//! the compositor turns into pixels.

mod digest;
mod draw;
mod letters;
mod node;
mod resolve;
mod svg;
mod text;

pub use draw::{
    Bitmap, CURVE_TOLERANCE, Command, DrawList, Geometry, ItemFrame, Layer, Letters, Paint,
    PictureRef, PictureSource, bounds_of,
};
pub use node::{
    Color, Fill, Fit, MAX_STOPS, Node, NodeContent, Outline, Shadow, Shape, Stop, Stroke,
};
pub use resolve::{Resolver, SceneError, scale_of, turn};
pub use svg::Drawing;
pub use text::{
    FontName, Fonts, Laid, Line, Marker, Panel, PanelRect, PlacedGlyph, Run, STEM_ROOM, TextAlign,
    TextNode, TextPart, TextSpan, TextStyle, TextWidth, stem_growth,
};

/// The versions this crate's types are made of.
pub use {kurbo, peniko, usvg};
