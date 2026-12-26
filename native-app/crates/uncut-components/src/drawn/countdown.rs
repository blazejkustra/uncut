use uncut_scene::{Cap, Color, Fill, Node, Outline, Sector, Shape, Stroke};

use crate::parts::{Css, Draw, MIDDLE, Posed, ease_out, evenly};
use crate::words::Words;

const TRACK: Css = Css("#FFFFFF2E");
/// How much larger a number is when it lands.
const POP: f64 = 0.18;

pub fn draw(draw: &Draw) -> Node {
    let side = draw.w.min(draw.h);
    let color = draw.color("color", draw.fg()).color();
    let from = uncut_compat::number::round(draw.props.number("from", 5.0)).max(1.0);
    let left = (1.0 - draw.local / draw.duration).clamp(0.0, 1.0);
    let mut parts = Vec::new();
    if !draw.props.is_off("ring") {
        let track = draw.color("track", TRACK).color();
        parts.push(ring(draw, side, 1.0, Cap::Butt, track));
        parts.push(ring(draw, side, left, Cap::Round, color));
    }
    let number = (from * left - 1e-9).ceil().max(0.0).to_string();
    let size = side * 0.5 / (number.len() as f64 * 0.6).max(1.0);
    let turn = draw.duration / from;
    let within = draw.local - (draw.local / turn).floor() * turn;
    let pop = 1.0 + POP * (1.0 - ease_out(within / (0.25 * draw.fps)));
    let number = Words::new(number, size, 700.0, color).line_height(1.0);
    let number = number.node().posed(MIDDLE, evenly(pop), 0.0);
    parts.push(draw.in_the_middle(number));
    draw.whole(parts)
}

/// A share of a circle, clockwise from the top.
fn ring(draw: &Draw, side: f64, share: f64, cap: Cap, color: Color) -> Node {
    let width = side * 0.07;
    let circle = Outline::Sector(Sector {
        inner: None,
        from: 0.0,
        to: 360.0 * share,
        radius: 0.0,
    });
    let line = Stroke {
        cap,
        ..Stroke::new(width, Fill::Solid(color))
    };
    let own = side - width;
    let [x, y] = [(draw.w - own) / 2.0, (draw.h - own) / 2.0];
    Node::shape(Shape::new(circle).stroked(line)).at(x, y, own, own)
}
