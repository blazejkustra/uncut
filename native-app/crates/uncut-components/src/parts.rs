//! What the components are made of: their props, boxes, moves and pictures.

use std::sync::Arc;

use serde_json::Value;
use uncut_core::clip_box::Size;
use uncut_model::Object;
use uncut_scene::{
    Color, Fill, Fit, Flex, Node, NodeContent, Outline, PictureRef, Place, Shadow, Shape, Stroke,
};

use crate::theme::ThemeStyle;

pub use crate::theme::Css;

pub const WHITE: Css = Css("#FFFFFF");
pub const DARK: Css = Css("#0A0A0B");
const BLACK: Color = Color([0.0, 0.0, 0.0, 1.0]);

/// Lighter fills than this get dark letters.
const LIGHT: f64 = 0.45;
/// How far `back_out` goes beyond its end.
const OVERSHOOT: f64 = 1.70158;

/// What a component is drawn from. Lengths are canvas pixels, times are frames.
pub struct Draw<'a> {
    pub props: Props<'a>,
    pub w: f64,
    pub h: f64,
    /// Since the item's start.
    pub local: f64,
    pub fps: f64,
    pub duration: f64,
    pub theme: &'a ThemeStyle<'a>,
    /// The picture of a media, by its id.
    pub pictures: &'a dyn Fn(&str) -> Option<Shown>,
}

impl<'a> Draw<'a> {
    /// The share of a move that is done, before 0 and after 1 outside of it. Both times are seconds.
    pub fn share(&self, from: f64, length: f64) -> f64 {
        (self.local - from * self.fps) / (length * self.fps)
    }

    pub fn color(&self, name: &str, fallback: Css<'a>) -> Css<'a> {
        self.theme.css(self.props.get_text(name), fallback.0)
    }

    pub fn accent(&self) -> Css<'a> {
        self.theme.token_css("accent")
    }

    pub fn fg(&self) -> Css<'a> {
        self.theme.token_css("fg")
    }

    pub fn mute(&self) -> Css<'a> {
        self.theme.token_css("mute")
    }

    /// The picture that a prop names by its media.
    pub fn picture(&self, name: &str) -> Option<Shown> {
        let media = self.props.get(name)?.get("media")?.as_str()?;
        (self.pictures)(media)
    }

    /// How large it is drawn, against the size it is designed for.
    pub fn against(&self, w: f64, h: f64) -> f64 {
        (self.w / w).min(self.h / h)
    }

    /// Nodes in the component's own box.
    pub fn whole(&self, children: Vec<Node>) -> Node {
        Node::group(children).at(0.0, 0.0, self.w, self.h)
    }

    pub fn in_the_middle(&self, child: Node) -> Node {
        in_the_middle_of([0.0, 0.0, self.w, self.h], vec![child])
    }

    pub fn area(&self) -> [f64; 4] {
        [0.0, 0.0, self.w, self.h]
    }
}

/// The props of a component. One of the wrong type counts as missing.
#[derive(Clone, Copy)]
pub struct Props<'a>(pub Option<&'a Object>);

impl<'a> Props<'a> {
    pub fn get(self, name: &str) -> Option<&'a Value> {
        self.0?.get(name)
    }

    pub fn get_text(self, name: &str) -> Option<&'a str> {
        self.get(name)?.as_str()
    }

    pub fn text(self, name: &str) -> &'a str {
        self.get_text(name).unwrap_or_default()
    }

    /// One of the known words, else the first of them.
    pub fn one_of(self, name: &str, known: &[&'static str]) -> &'static str {
        let own = self.text(name);
        let own = known.iter().find(|word| **word == own);
        own.unwrap_or(&known[0])
    }

    pub fn number(self, name: &str, fallback: f64) -> f64 {
        self.get(name).and_then(Value::as_f64).unwrap_or(fallback)
    }

    pub fn is(self, name: &str) -> bool {
        self.get(name) == Some(&Value::Bool(true))
    }

    pub fn is_off(self, name: &str) -> bool {
        self.get(name) == Some(&Value::Bool(false))
    }

    pub fn list(self, name: &str) -> &'a [Value] {
        let list = self.get(name).and_then(Value::as_array);
        list.map_or(&[], Vec::as_slice)
    }
}

pub fn text_in<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// The picture of a media, as components show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub source: Source,
    /// Without it, a picture is placed by whoever draws it.
    pub size: Option<Size>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Picture(PictureRef),
    /// The text of an SVG file.
    Drawing(Arc<str>),
}

/// How a picture lies in its box: which point stays in sight, as shares, and how far it is zoomed
/// in about that point.
#[derive(Clone, Copy)]
pub struct Crop {
    pub fit: Fit,
    pub focus: [f64; 2],
    pub zoom: f64,
}

impl Crop {
    pub const CONTAIN: Self = Self {
        fit: Fit::Contain,
        focus: [0.5, 0.5],
        zoom: 1.0,
    };
}

impl Shown {
    pub fn node(self, [x, y, w, h]: [f64; 4], radius: f64, crop: Crop) -> Node {
        let area = self.size.map(|size| crop.lay_out([w, h], size));
        let [left, top, width, height] = area.unwrap_or([0.0, 0.0, w, h]);
        let zoom = if area.is_some() { crop.zoom } else { 1.0 };
        let [across, down] = [w * crop.focus[0], h * crop.focus[1]];
        let content = match self.source {
            Source::Drawing(markup) => NodeContent::Svg { markup },
            Source::Picture(picture) => NodeContent::Image {
                picture,
                fit: area.map_or(crop.fit, |_| Fit::Fill),
                radius: 0.0,
                focus: crop.focus,
            },
        };
        let picture = Node {
            anchor: [(across - left) / width, (down - top) / height],
            scale: [zoom; 2],
            ..Node::new(content).at(across, down, width, height)
        };
        clipped([x, y, w, h], radius, vec![picture])
    }
}

impl Crop {
    /// As `object-fit` and `object-position` lay a picture out, on whole pixels.
    fn lay_out(self, [w, h]: [f64; 2], size: Size) -> [f64; 4] {
        let [across, down] = [w / size.width, h / size.height];
        let scale = match self.fit {
            Fit::Cover => across.max(down),
            Fit::Contain => across.min(down),
            Fit::Fill => return [0.0, 0.0, w, h],
        };
        let [width, height] = [size.width * scale, size.height * scale];
        let left = ((w - width) * self.focus[0]).round();
        let top = ((h - height) * self.focus[1]).round();
        let right = ((w - width) * self.focus[0] + width).round();
        let bottom = ((h - height) * self.focus[1] + height).round();
        [left, top, (right - left).max(1.0), (bottom - top).max(1.0)]
    }
}

/// A cubic ease out.
pub fn ease_out(share: f64) -> f64 {
    let left = 1.0 - share.clamp(0.0, 1.0);
    1.0 - left * left * left
}

/// An ease out that goes a little too far and comes back.
pub fn back_out(share: f64) -> f64 {
    let left = share.clamp(0.0, 1.0) - 1.0;
    1.0 + (OVERSHOOT + 1.0) * left * left * left + OVERSHOOT * left * left
}

/// Down to `depth` and back over the time from 0 to 1.
pub fn dip(share: f64, depth: f64) -> f64 {
    if (0.0..1.0).contains(&share) {
        1.0 - depth * libm::sin(share * std::f64::consts::PI)
    } else {
        1.0
    }
}

/// Up to two decimals.
pub fn number_label(number: f64) -> String {
    uncut_compat::number::to_text(uncut_compat::number::round(number * 100.0) / 100.0)
}

/// Dark or white, whichever reads on this fill. Only colours in hex are looked at.
pub fn ink_on(fill: Css) -> Css<'static> {
    let digits = fill.0.trim().strip_prefix('#');
    let is_hex = digits.is_some_and(|digits| matches!(digits.len(), 3 | 5 | 6 | 8));
    if !is_hex {
        return WHITE;
    }
    let [red, green, blue, _] = fill.color().0.map(|part| linear(f64::from(part)));
    let light = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    if light > LIGHT { DARK } else { WHITE }
}

fn linear(part: f64) -> f64 {
    if part <= 0.03928 {
        part / 12.92
    } else {
        libm::pow((part + 0.055) / 1.055, 2.4)
    }
}

pub fn white(opacity: f64) -> Color {
    WHITE.color().with_opacity(opacity)
}

/// A black shadow below.
pub fn shadow(y: f64, blur: f64, opacity: f64) -> Shadow {
    Shadow {
        x: 0.0,
        y,
        blur,
        color: BLACK.with_opacity(opacity),
    }
}

/// The same as CSS's `drop-shadow` filter, whose blur is a sigma.
pub fn drop_shadow(y: f64, sigma: f64, opacity: f64) -> Shadow {
    shadow(y, 2.0 * sigma, opacity)
}

pub fn sheet([x, y, w, h]: [f64; 4], radius: f64, color: Color) -> Node {
    let radius = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    Node::shape(Shape::rounded(radius).filled(Fill::Solid(color))).at(x, y, w, h)
}

pub fn ellipse([x, y, w, h]: [f64; 4], color: Color) -> Node {
    Node::shape(Shape::new(Outline::Ellipse).filled(Fill::Solid(color))).at(x, y, w, h)
}

/// How thick CSS draws a border of this width: in whole pixels, at least one.
pub fn border_width(width: f64) -> f64 {
    if width > 0.0 {
        width.floor().max(1.0)
    } else {
        0.0
    }
}

/// A line along the inside of a box's edge, as CSS draws borders.
pub fn border([x, y, w, h]: [f64; 4], radius: f64, width: f64, color: Color) -> Node {
    let half = width / 2.0;
    let line = Stroke::new(width, Fill::Solid(color));
    let radius = radius.min(w / 2.0).min(h / 2.0);
    Node::shape(Shape::rounded((radius - half).max(0.0)).stroked(line)).at(
        x + half,
        y + half,
        (w - width).max(0.0),
        (h - width).max(0.0),
    )
}

/// SVG path data in its parent's pixels.
pub fn path(data: String, fill: Option<Color>, stroke: Option<Stroke>) -> Node {
    Node::shape(Shape {
        fill: fill.map(Fill::Solid),
        stroke,
        ..Shape::new(Outline::Path(data.into()))
    })
}

pub fn drawing(markup: String, [x, y, w, h]: [f64; 4]) -> Node {
    let markup = markup.into();
    Node::new(NodeContent::Svg { markup }).at(x, y, w, h)
}

pub fn clipped([x, y, w, h]: [f64; 4], radius: f64, children: Vec<Node>) -> Node {
    let clip = Some(radius.min(w / 2.0).min(h / 2.0).max(0.0));
    Node::new(NodeContent::Group {
        children,
        clip,
        mask: None,
    })
    .at(x, y, w, h)
}

pub fn row(gap: f64, children: Vec<Node>) -> Flex {
    Flex {
        children,
        gap,
        align: Place::Center,
        ..Flex::default()
    }
}

pub fn column(gap: f64, children: Vec<Node>) -> Flex {
    Flex {
        children,
        gap,
        is_column: true,
        ..Flex::default()
    }
}

/// A column of `children` in the middle of an area.
pub fn in_the_middle_of([x, y, w, h]: [f64; 4], children: Vec<Node>) -> Node {
    let column = Flex {
        align: Place::Center,
        justify: Place::Center,
        ..column(0.0, children)
    };
    Node::flex(column).at(x, y, w, h)
}

/// A row or column on a rounded sheet.
pub fn on_a_sheet(flex: Flex, radius: f64, color: Color) -> Node {
    let panel = Shape::rounded(radius).filled(Fill::Solid(color));
    Node::flex(Flex {
        panel: Some(panel),
        ..flex
    })
}

pub trait Posed: Sized {
    fn faded(self, opacity: f64) -> Self;
    fn moved(self, x: f64, y: f64) -> Self;
    /// On its way in: moved with its pixels, like by a transform.
    fn shifted(self, x: f64, y: f64) -> Self;
    fn shaded(self, shadow: Shadow) -> Self;
    /// Scaled and turned about a point of its box, as shares. In a row or column.
    fn posed(self, anchor: [f64; 2], scale: [f64; 2], degrees: f64) -> Self;
    /// The same for a node with a box of its own.
    fn posed_there(self, anchor: [f64; 2], scale: [f64; 2], degrees: f64) -> Self;
}

impl Posed for Node {
    fn faded(self, opacity: f64) -> Self {
        Self {
            opacity: self.opacity * opacity.clamp(0.0, 1.0),
            ..self
        }
    }

    fn moved(self, x: f64, y: f64) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..self
        }
    }

    fn shifted(self, x: f64, y: f64) -> Self {
        Self {
            shift: [x, y],
            ..self
        }
    }

    fn shaded(self, shadow: Shadow) -> Self {
        Self {
            shadow: Some(shadow),
            ..self
        }
    }

    fn posed(self, anchor: [f64; 2], scale: [f64; 2], degrees: f64) -> Self {
        Self {
            anchor,
            scale,
            rotate: degrees,
            ..self
        }
    }

    fn posed_there(self, anchor: [f64; 2], scale: [f64; 2], degrees: f64) -> Self {
        let [w, h] = [self.w, self.h].map(Option::unwrap_or_default);
        self.moved(anchor[0] * w, anchor[1] * h)
            .posed(anchor, scale, degrees)
    }
}

pub const MIDDLE: [f64; 2] = [0.5, 0.5];

pub fn evenly(scale: f64) -> [f64; 2] {
    [scale; 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_dark_on_light_fills_in_hex_only() {
        for (fill, ink) in [
            ("#FFC531", DARK),
            ("#fff", DARK),
            ("#FFFFFF80", DARK),
            ("#2F80FF", WHITE),
            ("white", WHITE),
        ] {
            assert_eq!(ink_on(Css(fill)), ink, "{fill}");
        }
    }

    #[test]
    fn a_crop_keeps_its_focus_in_sight() {
        let size = Size {
            width: 200.0,
            height: 100.0,
        };
        let crop = Crop {
            fit: Fit::Cover,
            focus: [0.25, 0.5],
            zoom: 2.0,
        };
        assert_eq!(
            crop.lay_out([100.0, 100.0], size),
            [-25.0, 0.0, 200.0, 100.0]
        );
        let whole = Crop::CONTAIN.lay_out([100.0, 100.0], size);
        assert_eq!(whole, [0.0, 25.0, 100.0, 50.0]);
    }
}
