use uncut_scene::{Flex, Node, Place};

use crate::glyphs::Mark;
use crate::parts::{
    Css, DARK, Draw, MIDDLE, Posed, WHITE, back_out, column, ease_out, ellipse, evenly, ink_on,
    shadow, sheet,
};
use crate::words::{Words, fit_size};

const STYLES: [&str; 3] = ["pill", "solid", "minimal"];

pub fn draw(draw: &Draw) -> Node {
    let style = draw.props.one_of("style", &STYLES);
    let mark = Mark::of(draw, "youtube");
    let label = draw.props.text("label");
    let handle = draw.props.text("handle");
    let height = draw.h.min(draw.w * 0.5);
    let icon = height * 0.74;
    let pad = (height - icon) / 2.0;
    let left = pad + icon + height * 0.26;
    let width = (draw.w - left - height * 0.4).max(1.0);
    let ink = match style {
        "pill" => draw.color("text", DARK),
        "solid" => ink_on(mark.tint),
        _ => WHITE,
    }
    .color();
    let dark = (style == "minimal").then(|| shadow(2.0, 12.0, 0.45));
    let mut lines = Vec::new();
    if !label.is_empty() {
        let size = fit_size(label, height * 0.2, width, 0.6);
        let words = Words::new(label.to_uppercase(), size, 600.0, ink.with_opacity(0.7));
        let words = words.line_height(1.1).spaced(0.06).shaded(dark);
        lines.push(words.node());
    }
    let most = height * if label.is_empty() { 0.4 } else { 0.34 };
    let size = fit_size(handle, most, width, 0.55);
    let words = Words::new(handle, size, 700.0, ink);
    let words = words.line_height(1.1).spaced(-0.01).shaded(dark);
    lines.push(words.node());
    let lines = Flex {
        justify: Place::Center,
        ..column(height * 0.02, lines)
    };
    let arrived = ease_out(draw.share(0.3, 0.45));
    let lines = Node::flex(lines)
        .at(left, 0.0, width, draw.h)
        .faded(arrived)
        .shifted((1.0 - arrived) * -height * 0.3, 0.0);
    let mut parts = Vec::new();
    if style != "minimal" {
        parts.push(panel(draw, style, mark, height));
    }
    let circle = [pad, (draw.h - icon) / 2.0, icon, icon];
    parts.push(badge(draw, style, mark, circle));
    parts.push(lines);
    draw.whole(parts)
}

/// It opens from its left end.
fn panel(draw: &Draw, style: &str, mark: Mark, height: f64) -> Node {
    let open = ease_out(draw.share(0.15, 0.5));
    let shown = draw.w - (1.0 - open) * (draw.w - height);
    let color = if style == "solid" {
        mark.tint
    } else {
        draw.color("background", WHITE)
    };
    let area = [0.0, (draw.h - height) / 2.0, shown, height];
    sheet(area, height / 2.0, color.color())
}

/// The platform's mark on its colour, or on white when the panel has that colour.
fn badge(draw: &Draw, style: &str, mark: Mark, [x, y, w, h]: [f64; 4]) -> Node {
    let (ground, ink) = if style == "solid" {
        let ink = match (ink_on(mark.tint), mark.is_brand) {
            (WHITE, _) => mark.tint,
            (_, true) => Css("#000000"),
            _ => DARK,
        };
        (WHITE, ink)
    } else {
        (mark.tint, mark.ink())
    };
    let pop = back_out(draw.share(0.0, 0.35)).max(0.0);
    Node::group(vec![
        ellipse([0.0, 0.0, w, h], ground.color()),
        mark.glyph([0.0, 0.0, w], ink),
    ])
    .at(x, y, w, h)
    .posed_there(MIDDLE, evenly(pop), 0.0)
}
