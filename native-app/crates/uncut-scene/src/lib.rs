//! What is drawn beside footage: nodes, the lines of their texts, and the flat list of commands that
//! the compositor turns into pixels.

mod boxes;
mod component;
mod digest;
mod draw;
mod flex;
mod globe;
mod letters;
mod limits;
mod looks;
mod node;
mod on_pixels;
mod pieces;
mod resolve;
mod shapes;
mod space;
mod sub_frames;
mod svg;
mod text;

pub use boxes::NodeBox;
pub use component::{ComponentDrawing, ComponentSource, ComponentUse};
pub use draw::{
    BLUR_REACH, Backdrop, Bitmap, CURVE_TOLERANCE, Command, DrawList, Geometry, Homography,
    ItemFrame, Layer, Letters, Light, Paint, PictureRef, PictureSource, Piece, Shade, StrokeLine,
    bounds_of, corners_of,
};
pub use globe::{Globe, GlobeArc, GlobePoint, GlobeView};
pub use node::{
    Blend, Cap, Color, Confetti, Fill, Fit, Flex, Glow, MAX_STOPS, Node, NodeContent, Outline,
    Particles, Place, Sector, Shader, Shadow, Shape, Stop, Stroke, Tilt,
};
pub use resolve::{Resolver, SceneError, scale_of, turn};
pub use space::{
    Camera, Corner, Environment, Form, Lamp, LetterMove, Letters3d, Map, Material, Matrix, Part,
    Pose, Solid, Space, SpaceDrawing, Triangles, Vector,
};
pub use sub_frames::Shutter;
pub use svg::Drawing;
pub use text::{
    FONT_ENDINGS, FontName, FontProblem, Fonts, Laid, LetterHeights, Line, Marker, Panel,
    PanelRect, PlacedGlyph, Run, STEM_ROOM, StandIn, TextAlign, TextNode, TextPart, TextSpan,
    TextStyle, TextWidth, family_in, has_emoji, has_names, is_family, is_font_file, read_font,
    stem_growth,
};

/// The versions this crate's types are made of.
pub use {kurbo, peniko, usvg};
