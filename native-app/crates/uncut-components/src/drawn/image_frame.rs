use uncut_scene::{Color, Fill, Fit, Node, Shape};

use crate::glyphs::outlines;
use crate::parts::{Crop, Css, Draw, Posed, WHITE, border, border_width, shadow, sheet, white};

const PICTURE: &str = r#"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.09-3.09a2 2 0 0 0-2.82 0L6 21"/>"#;
const EMPTY: [Css; 2] = [Css("#2A2A2F"), Css("#18181B")];

pub fn draw(draw: &Draw) -> Node {
    let props = draw.props;
    let (w, h) = (draw.w, draw.h);
    let radius = props.number("radius", 0.0).min(w.min(h) / 2.0).max(0.0);
    let edge = border_width(props.number("borderWidth", 0.0));
    let mut parts = Vec::new();
    if props.is("shadow") {
        let k = w.min(h) / 500.0;
        let ground = sheet(draw.area(), radius, Color::TRANSPARENT);
        parts.push(ground.shaded(shadow(18.0 * k, 48.0 * k, 0.45)));
    }
    let inside = [
        edge,
        edge,
        (w - 2.0 * edge).max(0.0),
        (h - 2.0 * edge).max(0.0),
    ];
    let inner_radius = (radius - edge).max(0.0);
    parts.extend(match draw.picture("image") {
        Some(picture) => vec![picture.node(inside, inner_radius, crop(draw))],
        None => empty(inside, inner_radius, w.min(h) * 0.3),
    });
    if edge > 0.0 {
        let color = draw.color("border", WHITE).color();
        parts.push(border(draw.area(), radius, edge, color));
    }
    draw.whole(parts)
}

fn crop(draw: &Draw) -> Crop {
    let percent = |name| draw.props.number(name, 50.0).clamp(0.0, 100.0) / 100.0;
    Crop {
        fit: match draw.props.text("fit") {
            "contain" => Fit::Contain,
            _ => Fit::Cover,
        },
        focus: [percent("focusX"), percent("focusY")],
        zoom: draw.props.number("zoom", 1.0).clamp(1.0, 4.0),
    }
}

/// The sign for a picture that isn't there yet.
fn empty([x, y, w, h]: [f64; 4], radius: f64, size: f64) -> Vec<Node> {
    let [from, to] = EMPTY.map(Css::color);
    let ground = Fill::Linear {
        angle: 135.0,
        stops: vec![(0.0, from), (1.0, to)],
    };
    let ground = Node::shape(Shape::rounded(radius).filled(ground)).at(x, y, w, h);
    let middle = [x + (w - size) / 2.0, y + (h - size) / 2.0, size, size];
    vec![ground, outlines(PICTURE, white(0.45), 1.5, middle)]
}
