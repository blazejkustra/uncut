use uncut_scene::{Color, Fill, Flex, Node, Outline, Place, Shape, Stroke};

use crate::glyphs::svg_color;
use crate::parts::{
    Css, DARK, Draw, Posed, WHITE, border_width, column, drawing, ease_out, ellipse, on_a_sheet,
    shadow,
};
use crate::words::{Words, fit_size};

const RED: Css = Css("#FF3B30");
const BLACK: Css = Css("#000000");
const PIN: &str = "M19 49C19 49 2 30.5 2 18.5A17 17 0 0 1 36 18.5C36 30.5 19 49 19 49Z";
/// Seconds: when the pin first touches the ground, when it lies still, and between two rings.
const TOUCH: f64 = 0.35;
const LANDED: f64 = 0.7;
const PERIOD: f64 = 1.6;

pub fn draw(draw: &Draw) -> Node {
    let color = draw.color("color", RED).color();
    let label = draw.props.text("label");
    let detail = draw.props.text("detail");
    let has_card = !(label.is_empty() && detail.is_empty());
    let side = draw.w.min(draw.h);
    let height = side * 0.44;
    let width = height * 0.76;
    let tip = [draw.w / 2.0, draw.h * if has_card { 0.56 } else { 0.72 }];
    let (fall, squash) = drop(draw.local / draw.fps);
    let near = 1.0 + fall * 1.2;
    let shade = [
        tip[0] - width * 0.32 * near,
        tip[1] - width * 0.07,
        width * 0.64 * near,
        width * 0.14,
    ];
    let mut parts = Vec::new();
    parts.extend(ring(draw, tip, width, border_width(side * 0.012), color));
    parts.push(ellipse(shade, BLACK.color().with_opacity(0.35 * near)));
    let area = [tip[0] - width / 2.0, tip[1] - height, width, height];
    let pin = pin(area, color).moved(0.0, fall * height);
    parts.push(pin.posed_there([0.5, 1.0], [1.0, squash], 0.0));
    if has_card {
        parts.push(card(draw, label, detail, side, tip[1]));
    }
    draw.whole(parts)
}

/// How far above the ground it is, against its height, and how much of its height is left.
fn drop(seconds: f64) -> (f64, f64) {
    if seconds >= LANDED {
        return (0.0, 1.0);
    }
    if seconds < TOUCH {
        let share = seconds / TOUCH;
        return (-(1.0 - share * share) * 0.6, 1.0);
    }
    let share = (seconds - TOUCH) / TOUCH;
    let arc = |share: f64| libm::sin(share * std::f64::consts::PI);
    (-arc(share) * 0.08, 1.0 - 0.12 * arc((share * 3.0).min(1.0)))
}

fn pin(area: [f64; 4], color: Color) -> Node {
    let color = svg_color(color);
    let markup = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 50"><path d="{PIN}" fill="{color}" stroke="#000000" stroke-opacity="0.18" stroke-width="1.2"/><circle cx="19" cy="18.5" r="7" fill="#FFFFFF"/></svg>"##
    );
    drawing(markup, area)
}

/// Grows from the tip and fades, again and again.
fn ring(draw: &Draw, [x, y]: [f64; 2], width: f64, edge: f64, color: Color) -> Option<Node> {
    let landed = draw.local - LANDED * draw.fps;
    if draw.props.is_off("pulse") || landed < 0.0 {
        return None;
    }
    let period = uncut_compat::number::round(PERIOD * draw.fps).max(2.0);
    let share = (landed % period) / period;
    let [w, h] = [1.8, 0.5].map(|side| width * side * (0.3 + share));
    let color = color.with_opacity(0.9 * (1.0 - share));
    let line = Shape::new(Outline::Ellipse).stroked(Stroke::new(edge, Fill::Solid(color)));
    Some(Node::shape(line).at(
        x - w / 2.0 + edge / 2.0,
        y - h / 2.0 + edge / 2.0,
        (w - edge).max(0.0),
        (h - edge).max(0.0),
    ))
}

fn card(draw: &Draw, label: &str, detail: &str, side: f64, tip: f64) -> Node {
    let ink = DARK.color();
    let width = draw.w * 0.86;
    let mut lines = Vec::new();
    if !label.is_empty() {
        let size = fit_size(label, side * 0.1, width, 0.56);
        lines.push(Words::new(label, size, 700.0, ink).line_height(1.15).node());
    }
    if !detail.is_empty() {
        let size = fit_size(detail, side * 0.065, width, 0.55);
        let words = Words::new(detail, size, 500.0, ink.with_opacity(0.6));
        lines.push(words.line_height(1.2).node());
    }
    let [down, across] = [side * 0.025, side * 0.05];
    let card = Flex {
        align: Place::Center,
        padding: [down, across, down, across],
        ..column(0.0, lines)
    };
    let card = on_a_sheet(card, side * 0.04, WHITE.color());
    let card = card.shaded(shadow(side * 0.015, side * 0.05, 0.28));
    let arrived = ease_out(draw.share(0.45, 0.4));
    let line = Flex {
        align: Place::Center,
        ..column(0.0, vec![card])
    };
    Node {
        w: Some(draw.w),
        ..Node::flex(line)
    }
    .moved(0.0, tip + side * 0.06)
    .shifted(0.0, (1.0 - arrived) * side * 0.04)
    .faded(arrived)
}
