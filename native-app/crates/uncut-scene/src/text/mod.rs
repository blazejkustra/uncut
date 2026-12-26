//! Text in lines: how it is styled, and where its letters lie.

mod drawing_fonts;
mod emoji;
mod fonts;
mod ink;
mod layout;
mod points;
mod shape;

use std::ops::Range;
use std::sync::Arc;

pub use fonts::{FontName, Fonts};
pub use layout::{Laid, Line, PanelRect, PlacedGlyph, Run};
pub(crate) use points::points_in;

pub(crate) use drawing_fonts::DrawingFonts;
pub(crate) use emoji::Bitmaps;
pub(crate) use layout::TextEngine;

use crate::node::{Color, Fill, Shadow, Stroke};

/// By how many canvas pixels a letter grows on each side, so that it looks as heavy as it does in a
/// browser, which draws light letters heavier.
const STEM_GROWTH: f64 = 0.3;
const LIGHT_STEM_GROWTH: f64 = 0.45;
/// The most room that growth takes around a run, corners included.
pub const STEM_ROOM: f64 = 2.0 * LIGHT_STEM_GROWTH;
const LIGHT: f32 = 0.5;

pub fn stem_growth(fill: &Fill) -> f64 {
    if fill.luma() > LIGHT {
        LIGHT_STEM_GROWTH
    } else {
        STEM_GROWTH
    }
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
}

/// A colour behind a few words, as with a text marker. It takes no space. Lengths are in em.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub color: Color,
    pub overhang: f64,
    pub radius: f64,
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
        }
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
    fn only_light_letters_grow_more() {
        let grey = |level: f32| Color([level, level, level, 1.0]);
        let between = |from, to| Fill::Linear {
            angle: 0.0,
            stops: vec![(0.0, grey(from)), (1.0, grey(to))],
        };
        assert_eq!(stem_growth(&Fill::Solid(grey(1.0))), LIGHT_STEM_GROWTH);
        assert_eq!(stem_growth(&Fill::Solid(grey(0.0))), STEM_GROWTH);
        assert_eq!(stem_growth(&between(0.7, 1.0)), LIGHT_STEM_GROWTH);
        assert_eq!(stem_growth(&between(0.0, 0.8)), STEM_GROWTH);
    }
}
