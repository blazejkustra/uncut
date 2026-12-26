use uncut_scene::{Color, Flex, Node, Place};

use crate::glyphs::Mark;
use crate::parts::{
    Crop, Css, DARK, Draw, MIDDLE, Posed, WHITE, back_out, column, ease_out, ellipse, evenly,
    in_the_middle_of, ink_on, shadow, sheet,
};
use crate::words::{Words, fit_size};

const TILE: Css = Css("#808080");

pub fn draw(draw: &Draw) -> Node {
    let k = draw.against(900.0, 260.0);
    let mark = Mark::of(draw, "social");
    let ground = draw.color("background", WHITE).color();
    let pad = 30.0 * k;
    let tile = (draw.h - 2.0 * pad).min(draw.w * 0.4).max(1.0);
    let pop = back_out(draw.share(0.1, 0.4)).max(0.0);
    let picture = Node::group(picture(draw, mark, tile, ground))
        .at(pad, (draw.h - tile) / 2.0, tile, tile)
        .posed_there(MIDDLE, evenly(pop), 0.0);
    let mut parts = vec![
        sheet(draw.area(), 30.0 * k, ground).shaded(shadow(18.0 * k, 48.0 * k, 0.28)),
        picture,
    ];
    let button = button(draw, mark, tile, pad);
    let button_room = button.as_ref().map_or(0.0, |(_, width)| width + 26.0 * k);
    let left = pad + tile + 30.0 * k;
    let width = (draw.w - left - pad - button_room).max(1.0);
    parts.push(words(draw, k, left, width));
    parts.extend(button.map(|(button, _)| button));
    let rise = ease_out(draw.share(0.0, 0.45));
    let card = draw.whole(parts);
    draw.whole(vec![card.faded(rise).shifted(0.0, (1.0 - rise) * 26.0 * k)])
}

/// The logo with the platform's badge on its corner, else the platform's own mark.
fn picture(draw: &Draw, mark: Mark, tile: f64, ground: Color) -> Vec<Node> {
    let radius = tile * 0.24;
    let whole = [0.0, 0.0, tile, tile];
    let Some(logo) = draw.picture("logo") else {
        return vec![
            sheet(whole, radius, mark.tint.color()),
            mark.glyph([0.0, 0.0, tile], mark.ink()),
        ];
    };
    let badge = tile * 0.36;
    let start = tile - badge * 0.8;
    let edge = (badge * 0.08).max(1.0);
    let grown = 1.0 + 2.0 * edge / badge;
    let inside = [tile * 0.1, tile * 0.1, tile * 0.8, tile * 0.8];
    vec![
        sheet(whole, radius, TILE.color().with_opacity(0.12)),
        logo.node(inside, radius * 0.6, Crop::CONTAIN),
        ellipse([start, start, badge, badge], ground).posed_there(MIDDLE, evenly(grown), 0.0),
        ellipse([start, start, badge, badge], mark.tint.color()),
        mark.glyph([start, start, badge], mark.ink()),
    ]
}

/// The button and its width.
fn button(draw: &Draw, mark: Mark, tile: f64, pad: f64) -> Option<(Node, f64)> {
    let label = draw.props.text("button");
    if label.is_empty() {
        return None;
    }
    let height = tile * 0.44;
    let size = fit_size(label, height * 0.4, draw.w * 0.24, 0.58);
    let width = label.chars().count() as f64 * 0.58 * size + height * 0.9;
    let ink = if mark.is_brand {
        mark.ink()
    } else {
        ink_on(mark.tint)
    };
    let words = Words::new(label, size, 700.0, ink.color()).node();
    let whole = [0.0, 0.0, width, height];
    let pop = back_out(draw.share(0.45, 0.4)).max(0.0);
    let button = Node::group(vec![
        sheet(whole, height * 0.24, mark.tint.color()),
        in_the_middle_of(whole, vec![words]),
    ])
    .at(draw.w - pad - width, (draw.h - height) / 2.0, width, height)
    .posed_there(MIDDLE, evenly(0.6 + 0.4 * pop), 0.0)
    .faded(pop);
    Some((button, width))
}

fn words(draw: &Draw, k: f64, left: f64, width: f64) -> Node {
    let ink = draw.color("text", DARK).color();
    let title = draw.props.text("title");
    let handle = draw.props.text("handle");
    let mut lines = Vec::new();
    if !title.is_empty() {
        let size = fit_size(title, 30.0 * k, width, 0.56);
        let words = Words::new(title, size, 600.0, ink.with_opacity(0.62));
        lines.push(words.line_height(1.15).node());
    }
    let most = if title.is_empty() { 60.0 } else { 54.0 } * k;
    let words = Words::new(handle, fit_size(handle, most, width, 0.56), 800.0, ink);
    lines.push(words.line_height(1.1).spaced(-0.015).node());
    let lines = Flex {
        justify: Place::Center,
        ..column(6.0 * k, lines)
    };
    let arrived = ease_out(draw.share(0.25, 0.45));
    Node::flex(lines)
        .at(left, 0.0, width, draw.h)
        .faded(arrived)
        .shifted((1.0 - arrived) * -24.0 * k, 0.0)
}
