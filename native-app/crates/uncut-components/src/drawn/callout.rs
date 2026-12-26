use uncut_scene::{Cap, Color, Fill, Node, Stroke};

use crate::parts::{
    DARK, Draw, MIDDLE, Posed, back_out, ease_out, evenly, in_the_middle_of, path, shadow, sheet,
};
use crate::words::{Words, fit_size};

const ARROWS: [&str; 5] = ["left", "right", "up", "down", "none"];
/// Half the angle of the arrow's head, in radians.
const HEAD: f64 = 0.5;

pub fn draw(draw: &Draw) -> Node {
    let arrow = draw.props.one_of("arrow", &ARROWS);
    let k = draw.against(560.0, 160.0);
    let color = draw.color("color", draw.accent()).color();
    let reach = match arrow {
        "none" => 0.0,
        "left" | "right" => (draw.w * 0.3).min(140.0 * k),
        _ => (draw.h * 0.4).min(70.0 * k),
    };
    let (pop, drawn) = if draw.props.is("pop") {
        let pop = back_out(draw.share(0.0, 0.35)).max(0.0);
        (pop, ease_out(draw.share(0.15, 0.35)))
    } else {
        (1.0, 1.0)
    };
    let mut parts = Vec::new();
    if arrow != "none" && drawn > 0.0 {
        parts.push(pointing(draw, arrow, reach, drawn, color));
    }
    let pill = pill(draw, arrow, reach, color);
    parts.push(pill.posed_there(side_of(arrow), evenly(pop), 0.0));
    draw.whole(parts)
}

/// The side the arrow leaves from.
fn side_of(arrow: &str) -> [f64; 2] {
    match arrow {
        "left" => [0.0, 0.5],
        "right" => [1.0, 0.5],
        "up" => [0.5, 0.0],
        "down" => [0.5, 1.0],
        _ => MIDDLE,
    }
}

fn pill(draw: &Draw, arrow: &str, reach: f64, color: Color) -> Node {
    let (w, h) = (draw.w, draw.h);
    let [x, y, w, h] = match arrow {
        "left" => [reach, 0.0, w - reach, h],
        "right" => [0.0, 0.0, w - reach, h],
        "up" => [0.0, reach, w, h - reach],
        "down" => [0.0, 0.0, w, h - reach],
        _ => [0.0, 0.0, w, h],
    };
    let k = draw.against(560.0, 160.0);
    let label = draw.props.text("label");
    let fitting = fit_size(label, 52.0 * k, w - h * 0.9, 0.56);
    let size = fitting.min(h * 0.42).max(6.0);
    let ink = draw.color("text", DARK).color();
    let words = Words::new(label, size, 700.0, ink).node();
    let whole = [0.0, 0.0, w, h];
    Node::group(vec![
        sheet(whole, h / 2.0, color).shaded(shadow(6.0 * k, 20.0 * k, 0.22)),
        in_the_middle_of(whole, vec![words]),
    ])
    .at(x, y, w, h)
}

/// The arrow from the pill to the edge of the box, as far as it is drawn.
fn pointing(draw: &Draw, arrow: &str, reach: f64, drawn: f64, color: Color) -> Node {
    let (w, h) = (draw.w, draw.h);
    let k = draw.against(560.0, 160.0);
    let width = (8.0 * k).max(2.0);
    let head = (width * 2.5).max(26.0 * k);
    let (from, to) = match arrow {
        "left" => ([reach, h / 2.0], [width, h / 2.0]),
        "right" => ([w - reach, h / 2.0], [w - width, h / 2.0]),
        "up" => ([w / 2.0, reach], [w / 2.0, width]),
        _ => ([w / 2.0, h - reach], [w / 2.0, h - width]),
    };
    let tip = [0, 1].map(|side| from[side] + (to[side] - from[side]) * drawn);
    let angle = libm::atan2(to[1] - from[1], to[0] - from[0]);
    let barb = |turned: f64| {
        let (sin, cos) = libm::sincos(angle + turned);
        format!("{} {}", tip[0] - head * cos, tip[1] - head * sin)
    };
    let data = format!(
        "M{} {}L{x} {y}M{}L{x} {y}L{}",
        from[0],
        from[1],
        barb(HEAD),
        barb(-HEAD),
        x = tip[0],
        y = tip[1],
    );
    let line = Stroke {
        cap: Cap::Round,
        ..Stroke::new(width, Fill::Solid(color))
    };
    path(data, None, Some(line))
}
