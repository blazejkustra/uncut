//! Text in lines: how it is styled, and where its letters lie.

mod advances;
mod drawing_fonts;
mod emoji;
mod font_files;
mod fonts;
mod ink;
mod interface;
mod layout;
mod points;
mod shape;
mod stand_ins;

use std::ops::Range;
use std::sync::Arc;

pub use emoji::has_emoji;
pub use font_files::{
    FONT_ENDINGS, FontProblem, family_in, has_names, is_family, is_font_file, read_font,
};
pub use fonts::{FontName, Fonts};
pub use layout::{Laid, Line, PanelRect, PlacedGlyph, Run};
pub(crate) use points::{outline_of, points_in};
pub use stand_ins::StandIn;

pub(crate) use drawing_fonts::DrawingFonts;
pub(crate) use emoji::Bitmaps;
pub(crate) use layout::TextEngine;

use uncut_maths::mix;

use crate::node::{Color, Fill, Shadow, Stroke};

/// By which share of its size a letter grows on each side, so that it looks as heavy as it does in a
/// browser on the Mac, which draws light letters heavier. Black and white, greys lie between.
const STEM_GROWTH: [f64; 2] = [0.006, 0.0115];
/// It grows no further than this many canvas pixels.
const MOST_GROWTH: [f64; 2] = [0.3, 0.45];
const BOLD: f64 = 700.0;

/// How much of it goes up. A browser's bold letters grow less in height than in width.
pub(crate) fn stem_lift(weight: f64) -> f64 {
    if weight < BOLD { 1.0 } else { 0.9 }
}

/// The most room that growth takes around a run on the canvas, corners included.
pub const STEM_ROOM: f64 = 2.0 * MOST_GROWTH[1];

/// The same for letters of this size in their own pixels, however small they are drawn.
pub(crate) fn stem_room(size: f64) -> f64 {
    STEM_ROOM.max(2.0 * STEM_GROWTH[1] * size)
}

/// In the pixels of letters that are drawn `scale` times as large as they are set.
pub fn stem_growth(fill: &Fill, size: f64, scale: f64) -> f64 {
    let luma = f64::from(fill.luma()).clamp(0.0, 1.0);
    let between = |[dark, light]: [f64; 2]| mix(dark, light, luma);
    (between(STEM_GROWTH) * size).min(between(MOST_GROWTH) / scale)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// How wide the box of a text is, its panel's padding included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextWidth {
    Fixed(f64),
    /// As wide as its longest line, which breaks at this width.
    UpTo(f64),
    /// As wide as its longest line, which only breaks where the text does.
    Unbroken,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// The first of these that has a letter draws it.
    pub fonts: Arc<[FontName]>,
    pub size: f64,
    pub weight: f64,
    pub italic: bool,
    /// Times the size.
    pub line_height: f64,
    /// In em.
    pub letter_spacing: f64,
    /// Figures of one width, where the font has them.
    pub tabular: bool,
    pub align: TextAlign,
    pub width: TextWidth,
    /// The rest of a text with more lines is left out, and an ellipsis stands for it.
    pub max_lines: Option<usize>,
}

/// A part of a text that looks different. Ranges count bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    pub range: Range<usize>,
    pub color: Option<Color>,
    pub weight: Option<f64>,
    pub italic: Option<bool>,
    pub fonts: Option<Arc<[FontName]>>,
    /// Of the letters, times the size of the text.
    pub scale: f64,
    pub marker: Option<Marker>,
    /// How thick a line runs through the letters, in canvas pixels.
    pub strike: Option<f64>,
}

/// A colour behind a few words, as with a text marker. It takes no space. Lengths are in em.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub color: Color,
    pub overhang: f64,
    pub radius: f64,
    /// How far it goes above and below the baseline. Without it, as far as the font does.
    pub reach: Option<[f64; 2]>,
}

/// The panel behind a text.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub fill: Fill,
    /// On the left and right, and at the top and bottom.
    pub padding: [f64; 2],
    pub radius: f64,
    /// One panel around each line instead of one around the text.
    pub around_lines: bool,
}

/// A word or a letter that arrives or leaves. It moves about the middle of its line.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPart {
    pub range: Range<usize>,
    pub opacity: f64,
    pub scale: f64,
    /// Canvas pixels to the right and down.
    pub shift: [f64; 2],
    /// Degrees clockwise.
    pub rotate: f64,
    pub color: Option<Color>,
    /// Whether it lies on whole canvas pixels while it is scaled or turned, as in a browser. It then
    /// jumps from one to the next when its text moves.
    pub is_on_pixels: bool,
}

impl TextPart {
    /// One that looks as the rest of the text.
    pub fn still(range: Range<usize>) -> Self {
        Self {
            range,
            opacity: 1.0,
            scale: 1.0,
            shift: [0.0; 2],
            rotate: 0.0,
            color: None,
            is_on_pixels: false,
        }
    }

    pub(crate) fn is_posed(&self) -> bool {
        self.scale != 1.0 || self.rotate != 0.0
    }
}

/// How far letters reach above the baseline, in canvas pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LetterHeights {
    /// Of small letters without a stem, such as x.
    pub small: f64,
    pub capital: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextNode {
    pub text: Arc<str>,
    pub style: TextStyle,
    /// In order and without overlap. Between them the text looks as `style` says.
    pub spans: Arc<[TextSpan]>,
    pub fill: Fill,
    /// Drawn under the letters.
    pub stroke: Option<Stroke>,
    pub shadow: Option<Shadow>,
    pub panel: Option<Panel>,
    /// In order and without overlap. The rest of the text is there as it is.
    pub parts: Vec<TextPart>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_large_letters_grow_more() {
        let grey = |level: f32| Fill::Solid(Color([level, level, level, 1.0]));
        let grown = |level, size| stem_growth(&grey(level), size, 1.0);
        assert_eq!([grown(0.0, 100.0), grown(1.0, 100.0)], MOST_GROWTH);
        assert!((grown(1.0, 20.0) - 0.23).abs() < 1e-9 && (grown(0.0, 20.0) - 0.12).abs() < 1e-9);
        let stops = vec![(0.0, Color([0.0, 0.0, 0.0, 1.0])), (1.0, Color([1.0; 4]))];
        let fade = stem_growth(&Fill::Linear { angle: 0.0, stops }, 20.0, 1.0);
        assert!((fade - grown(0.5, 20.0)).abs() < 1e-6);
        let doubled = stem_growth(&grey(1.0), 100.0, 2.0);
        assert_eq!(doubled, MOST_GROWTH[1] / 2.0);
    }
}
