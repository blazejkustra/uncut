use std::fmt::Write as _;

use uncut_scene::{Cap, Color, Fill, Node, Outline, Shape, Stroke};

use crate::parts::{Draw, border, border_width, ellipse, path, sheet};

const KINDS: [&str; 7] = [
    "rectangle",
    "circle",
    "line",
    "arrow",
    "star",
    "triangle",
    "square",
];
const LINE: f64 = 12.0;
const POINTS: usize = 10;
/// How deep a star is cut in.
const INNER: f64 = 0.42;
/// A star looks centred this much below the middle.
const STAR_DROP: f64 = 0.06;

pub fn draw(draw: &Draw) -> Node {
    let fill = draw.color("fill", draw.accent());
    let width = draw.props.number("strokeWidth", 0.0).max(0.0);
    let has_stroke = draw.props.get("stroke").is_some();
    let stroke = has_stroke.then(|| draw.color("stroke", fill).color());
    let fill = fill.color();
    let children = match draw.props.one_of("kind", &KINDS) {
        "line" => line(draw, stroke.unwrap_or(fill), width),
        "arrow" => arrow(draw, stroke.unwrap_or(fill), width),
        kind @ ("star" | "triangle") => {
            let edge = stroke.filter(|_| width > 0.0).map(|color| (width, color));
            vec![polygon(kind, draw, fill, edge)]
        }
        "circle" => circle(draw, fill, stroke, width),
        _ => rectangle(draw, fill, stroke, width),
    };
    draw.whole(children)
}

fn round_line(width: f64, color: Color) -> Stroke {
    Stroke {
        cap: Cap::Round,
        ..Stroke::new(width, Fill::Solid(color))
    }
}

fn thickness(width: f64) -> f64 {
    if width > 0.0 { width } else { LINE }
}

fn shaft(draw: &Draw, color: Color, width: f64, end: f64) -> Node {
    let y = draw.h / 2.0;
    let data = format!("M{} {y}L{end} {y}", width / 2.0);
    path(data, None, Some(round_line(width, color)))
}

fn line(draw: &Draw, color: Color, width: f64) -> Vec<Node> {
    let width = thickness(width);
    vec![shaft(draw, color, width, draw.w - width / 2.0)]
}

fn arrow(draw: &Draw, color: Color, width: f64) -> Vec<Node> {
    let width = thickness(width);
    let head = (width * 3.0).max(draw.h * 0.45).min(draw.w * 0.4);
    let (back, middle) = (draw.w - head, draw.h / 2.0);
    let data = format!(
        "M{back} {}L{} {middle}L{back} {}Z",
        middle - head / 2.0,
        draw.w,
        middle + head / 2.0
    );
    let tip = path(data, Some(color), Some(round_line(width / 2.0, color)));
    vec![shaft(draw, color, width, draw.w - head * 0.6), tip]
}

fn polygon(kind: &str, draw: &Draw, fill: Color, edge: Option<(f64, Color)>) -> Node {
    let inset = edge.map_or(0.0, |(width, _)| width / 2.0);
    let corners = if kind == "star" {
        star(draw, inset)
    } else {
        let (right, bottom) = (draw.w - inset, draw.h - inset);
        vec![[draw.w / 2.0, inset], [right, bottom], [inset, bottom]]
    };
    let mut data = String::new();
    for [x, y] in corners {
        let step = if data.is_empty() { 'M' } else { 'L' };
        let _ = write!(data, "{step}{x} {y}");
    }
    data.push('Z');
    path(
        data,
        Some(fill),
        edge.map(|(width, color)| round_line(width, color)),
    )
}

fn star(draw: &Draw, inset: f64) -> Vec<[f64; 2]> {
    let [across, down] = [draw.w / 2.0 - inset, draw.h / 2.0 - inset];
    let corner = |index: usize| {
        let angle = (index as f64 * 36.0 - 90.0).to_radians();
        let (sin, cos) = libm::sincos(angle);
        let reach = if index % 2 == 1 { INNER } else { 1.0 };
        [
            draw.w / 2.0 + across * reach * cos,
            draw.h / 2.0 + STAR_DROP * down + down * reach * sin,
        ]
    };
    (0..POINTS).map(corner).collect()
}

fn circle(draw: &Draw, fill: Color, stroke: Option<Color>, width: f64) -> Vec<Node> {
    let mut nodes = vec![ellipse(draw.area(), fill)];
    let width = border_width(width);
    if let Some(color) = stroke.filter(|_| width > 0.0) {
        let edge = Shape::new(Outline::Ellipse).stroked(Stroke::new(width, Fill::Solid(color)));
        let half = width / 2.0;
        nodes.push(Node::shape(edge).at(
            half,
            half,
            (draw.w - width).max(0.0),
            (draw.h - width).max(0.0),
        ));
    }
    nodes
}

fn rectangle(draw: &Draw, fill: Color, stroke: Option<Color>, width: f64) -> Vec<Node> {
    let radius = draw.props.number("radius", 0.0);
    let radius = radius.min(draw.w.min(draw.h) / 2.0).max(0.0);
    let mut nodes = vec![sheet(draw.area(), radius, fill)];
    let width = border_width(width);
    if let Some(color) = stroke.filter(|_| width > 0.0) {
        nodes.push(border(draw.area(), radius, width, color));
    }
    nodes
}
