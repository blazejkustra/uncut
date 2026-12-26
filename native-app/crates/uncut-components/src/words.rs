//! The letters of components, in the fonts that Uncut brings along.

use uncut_scene::{
    Color, Fill, FontName, Marker, Node, NodeContent, Shadow, TextAlign, TextNode, TextSpan,
    TextStyle, TextWidth,
};

use crate::markup::pieces;
use crate::theme::component_fonts;

/// How far both fonts reach above and below the baseline, in em.
pub const ASCENT: f64 = 0.992;
pub const DESCENT: f64 = 0.31;
/// Keeps a height that is exactly the font's from ending up below it.
const LEEWAY: f64 = 1e-6;
const EMOJI_FONTS: [&str; 3] = ["Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji"];
const BOLD: f64 = 800.0;

/// The largest size up to `most` at which a text fits this width on one line, when its letters are
/// `advance` em wide on average.
pub fn fit_size(text: &str, most: f64, width: f64, advance: f64) -> f64 {
    let letters = text.chars().count() as f64;
    most.min(width / (letters * advance).max(1.0)).max(1.0)
}

/// The largest size up to `most` at which each of these texts fits.
pub fn fit_all<'a>(
    texts: impl Iterator<Item = &'a str>,
    most: f64,
    width: f64,
    advance: f64,
) -> f64 {
    let longest = texts.max_by_key(|text| text.chars().count());
    fit_size(longest.unwrap_or_default(), most, width, advance)
}

/// The height of a line without a height of its own.
pub fn natural_line(size: f64) -> f64 {
    (ASCENT * size).round() + (DESCENT * size).round()
}

/// How far the baseline lies below the top of a line this many sizes high.
pub fn baseline(size: f64, line_height: f64) -> f64 {
    let ascent = (ASCENT * size).round();
    let descent = (DESCENT * size).round();
    ((line_height * size - ascent - descent) / 2.0).floor() + ascent
}

/// One text, one line unless it has a width.
#[derive(Clone)]
pub struct Words(TextNode);

impl Words {
    pub fn new(text: impl Into<String>, size: f64, weight: f64, color: Color) -> Self {
        let size = size.max(0.1);
        Self(TextNode {
            text: text.into().into(),
            style: TextStyle {
                fonts: component_fonts(false),
                size,
                weight,
                italic: false,
                line_height: (natural_line(size) + LEEWAY) / size,
                letter_spacing: 0.0,
                tabular: false,
                align: TextAlign::Left,
                width: TextWidth::Unbroken,
                max_lines: None,
            },
            spans: Default::default(),
            fill: Fill::Solid(color),
            stroke: None,
            shadow: None,
            panel: None,
            parts: Vec::new(),
        })
    }

    /// [[accent]], **bold** and `mono` letters.
    pub fn marked(text: &str, size: f64, weight: f64, color: Color, accent: Color) -> Self {
        let mut words = Self::new("", size, weight, color);
        for piece in pieces(text) {
            let marks = piece.marks;
            words = words.with_span(
                &piece.text,
                Span {
                    color: marks.accent.then_some(accent),
                    weight: marks.bold.then_some(BOLD),
                    is_mono: marks.mono,
                    ..Span::default()
                },
            );
        }
        words
    }

    /// Adds letters that look different.
    pub fn with_span(mut self, text: &str, span: Span) -> Self {
        let start = self.0.text.len();
        self.0.text = format!("{}{text}", self.0.text).into();
        let mut spans = self.0.spans.to_vec();
        if !text.is_empty() {
            spans.push(TextSpan {
                range: start..self.0.text.len(),
                color: span.color,
                weight: span.weight,
                italic: None,
                fonts: span.is_mono.then(|| component_fonts(true)),
                scale: span.scale,
                marker: span.marker,
                strike: None,
            });
        }
        self.0.spans = spans.into();
        self
    }

    pub fn emoji_first(mut self) -> Self {
        let emoji = EMOJI_FONTS.map(FontName::named);
        let others = self.0.style.fonts.iter().cloned();
        self.0.style.fonts = emoji.into_iter().chain(others).collect();
        self
    }

    /// Letters that the font lacks come from the system's plain one, as the drawings ask for.
    pub fn like_in_drawings(mut self) -> Self {
        self.0.style.fonts = [
            FontName::named("DM Sans"),
            FontName::named("Helvetica"),
            FontName::AnySans,
        ]
        .into();
        self
    }

    pub fn mono(mut self) -> Self {
        self.0.style.fonts = component_fonts(true);
        self
    }

    /// Times the size.
    pub fn line_height(mut self, height: f64) -> Self {
        self.0.style.line_height = height;
        self
    }

    /// In em.
    pub fn spaced(mut self, spacing: f64) -> Self {
        self.0.style.letter_spacing = spacing;
        self
    }

    pub fn centred(mut self) -> Self {
        self.0.style.align = TextAlign::Center;
        self
    }

    pub fn right_aligned(mut self) -> Self {
        self.0.style.align = TextAlign::Right;
        self
    }

    pub fn wide(mut self, width: f64) -> Self {
        self.0.style.width = TextWidth::Fixed(width.max(0.0));
        self
    }

    pub fn at_most(mut self, width: f64) -> Self {
        self.0.style.width = TextWidth::UpTo(width.max(0.0));
        self
    }

    /// On one line that ends in an ellipsis when it has no room.
    pub fn cut_off(mut self) -> Self {
        self.0.style.max_lines = Some(1);
        self
    }

    pub fn shaded(mut self, shadow: Option<Shadow>) -> Self {
        self.0.shadow = shadow;
        self
    }

    /// With a line through all of it, this many pixels thick.
    pub fn struck(mut self, thickness: f64) -> Self {
        let mut spans = self.0.spans.to_vec();
        if spans.is_empty() && !self.0.text.is_empty() {
            spans.push(TextSpan {
                range: 0..self.0.text.len(),
                color: None,
                weight: None,
                italic: None,
                fonts: None,
                scale: 1.0,
                marker: None,
                strike: None,
            });
        }
        for span in &mut spans {
            span.strike = Some(thickness);
        }
        self.0.spans = spans.into();
        self
    }

    pub fn node(self) -> Node {
        Node::new(NodeContent::Text(Box::new(self.0)))
    }

    /// In a box of this width, which it may leave.
    pub fn in_a_slot(self, width: f64) -> Node {
        let height = self.0.style.size * self.0.style.line_height;
        Node::group(vec![self.node()]).sized(width, height)
    }

    pub fn at(self, x: f64, y: f64) -> Node {
        Node {
            x,
            y,
            ..self.node()
        }
    }
}

/// How letters of a text differ from the rest of it.
#[derive(Clone, Copy)]
pub struct Span {
    pub color: Option<Color>,
    pub weight: Option<f64>,
    pub is_mono: bool,
    pub scale: f64,
    pub marker: Option<Marker>,
}

impl Default for Span {
    fn default() -> Self {
        Self {
            color: None,
            weight: None,
            is_mono: false,
            scale: 1.0,
            marker: None,
        }
    }
}

/// The thickness of a line through letters that doesn't name one.
pub fn strike_of(size: f64) -> f64 {
    (size / 10.0).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_shrinks_to_fit_and_never_grows() {
        assert_eq!(fit_size("abcd", 40.0, 1000.0, 0.5), 40.0);
        assert_eq!(fit_size("abcd", 40.0, 40.0, 0.5), 20.0);
        assert_eq!(fit_size("", 40.0, 0.0, 0.5), 1.0);
    }

    #[test]
    fn a_line_is_as_high_as_its_font_in_whole_pixels() {
        assert_eq!(natural_line(20.0), 26.0);
        assert_eq!(baseline(20.0, 1.3), 20.0);
        assert_eq!(baseline(20.0, 2.0), 27.0);
    }
}
