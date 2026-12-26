use uncut_scene::{Color, Flex, Node, Place};

use crate::glyphs::svg_color;
use crate::parts::{
    Css, Draw, MIDDLE, Posed, WHITE, back_out, clipped, column, drawing, drop_shadow, evenly, row,
    shadow,
};
use crate::words::{Words, fit_size};

const GOLD: Css = Css("#FFC531");
const EMPTY: Css = Css("#FFFFFF40");
const STAR: &str =
    "M12 2.2l2.95 6.3 6.85.8-5.05 4.7 1.35 6.8L12 17.4l-6.1 3.4 1.35-6.8L2.2 9.3l6.85-.8z";
/// Between two stars, against the size of one.
const GAP: f64 = 0.12;
/// Seconds from one star to the next.
const PACE: f64 = 0.14;

pub fn draw(draw: &Draw) -> Node {
    let props = draw.props;
    let count = uncut_compat::number::round(props.number("stars", 5.0)).clamp(1.0, 10.0);
    let value = props.number("value", 4.5).clamp(0.0, count);
    let is_moving = !props.is_off("animate");
    let label = props.text("label");
    let label_size = fit_size(label, draw.h * 0.2, draw.w, 0.55);
    let label_room = if label.is_empty() {
        0.0
    } else {
        label_size * 1.5
    };
    let size = ((draw.h - label_room) * 0.94).min(draw.w / (count + (count - 1.0) * GAP));
    let [color, empty] = [("color", GOLD), ("empty", EMPTY)]
        .map(|(name, fallback)| draw.color(name, fallback).color());
    let stars = (0..count as u32).map(|index| {
        let index = f64::from(index);
        let at = index * PACE;
        let (grown, pop) = if is_moving {
            let pop = 0.7 + 0.3 * back_out(draw.share(at, 0.3));
            (draw.share(at, 0.2).clamp(0.0, 1.0), pop)
        } else {
            (1.0, 1.0)
        };
        let full = (value - index).clamp(0.0, 1.0) * grown;
        star(size, full, color, empty).posed(MIDDLE, evenly(pop), 0.0)
    });
    let stars = Node::flex(row(size * GAP, stars.collect()));
    let mut parts = vec![stars.shaded(drop_shadow(size * 0.04, size * 0.1, 0.3))];
    if !label.is_empty() {
        let words = Words::new(label, label_size, 600.0, draw.color("text", WHITE).color());
        let words = words.line_height(1.2).shaded(Some(shadow(2.0, 12.0, 0.45)));
        let below = Flex {
            padding: [label_size * 0.3, 0.0, 0.0, 0.0],
            ..row(0.0, vec![words.node()])
        };
        parts.push(Node::flex(below));
    }
    let parts = Flex {
        align: Place::Center,
        justify: Place::Center,
        ..column(0.0, parts)
    };
    draw.whole(vec![Node::flex(parts).at(0.0, 0.0, draw.w, draw.h)])
}

/// Filled from the left.
fn star(size: f64, full: f64, color: Color, empty: Color) -> Node {
    let area = [0.0, 0.0, size, size];
    let drawn = |color: Color, edge: f64| {
        let color = svg_color(color);
        let markup = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{STAR}" fill="{color}" stroke="{color}" stroke-width="{edge}" stroke-linejoin="round"/></svg>"#
        );
        drawing(markup, area)
    };
    let mut parts = vec![drawn(empty, 0.0)];
    if full > 0.0 {
        let share = [0.0, 0.0, size * full, size];
        parts.push(clipped(share, 0.0, vec![drawn(color, 0.6)]));
    }
    Node::group(parts).sized(size, size)
}
