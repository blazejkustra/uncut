use serde_json::Value;
use uncut_scene::{Fill, Flex, Node, Place, Shape, Stroke};

use crate::parts::{Crop, Css, Draw, border_width, column, on_a_sheet, row, sheet};
use crate::words::Words;

const GREY: Css = Css("#808080");

pub fn draw(draw: &Draw) -> Node {
    let props = draw.props;
    let own_size = props.get("size").and_then(Value::as_f64);
    let k = own_size.map_or(draw.against(1920.0, 1080.0), |size| {
        size * draw.w.min(draw.h) / 1080.0
    });
    let fg = draw.fg().color();
    let mut parts = Vec::new();
    if let Some(logo) = draw.picture("logo") {
        let area = [0.0, 0.0, draw.w * 0.6, 128.0 * k];
        parts.push(logo.node(area, 0.0, Crop::CONTAIN));
    }
    let title = props.text("title");
    if !title.is_empty() {
        let words = Words::marked(title, 92.0 * k, 700.0, fg, draw.accent().color());
        let words = words.line_height(1.08).spaced(-0.02).centred();
        parts.push(words.at_most(draw.w * 0.86).node());
    }
    let code = props.text("code");
    if !code.is_empty() {
        let k = own_size.map_or(k, |_| k.min(draw.w * 0.9 / code_width(code)));
        let words = Words::new(code, 40.0 * k, 500.0, fg).mono();
        parts.push(boxed(words.line_height(1.2).node(), k));
    }
    let url = props.text("url");
    if !url.is_empty() {
        let words = Words::new(url, 32.0 * k, 400.0, draw.mute().color()).mono();
        parts.push(words.line_height(1.2).at_most(draw.w).node());
    }
    let parts = Flex {
        align: Place::Center,
        justify: Place::Center,
        ..column(40.0 * k, parts)
    };
    let parts = Node::flex(parts).at(0.0, 0.0, draw.w, draw.h);
    let ground = props.get_text("background").map(|_| {
        let color = draw.color("background", draw.theme.token_css("bg"));
        sheet(draw.area(), 0.0, color.color())
    });
    draw.whole(ground.into_iter().chain([parts]).collect())
}

/// Of the box around code at its usual size.
fn code_width(code: &str) -> f64 {
    code.chars().count() as f64 * 24.0 + 71.0
}

/// Code in a box with an edge.
fn boxed(code: Node, k: f64) -> Node {
    let half = border_width(1.5 * k) / 2.0;
    let (radius, grey) = (16.0 * k, GREY.color());
    let edge = Stroke::new(2.0 * half, Fill::Solid(grey.with_opacity(0.3)));
    let [down, across] = [18.0 * k + half, 34.0 * k + half];
    let inside = Node::flex(Flex {
        padding: [down, across, down, across],
        panel: Some(Shape::rounded(radius - half).stroked(edge)),
        ..row(0.0, vec![code])
    });
    let around = Flex {
        padding: [half; 4],
        ..row(0.0, vec![inside])
    };
    on_a_sheet(around, radius, grey.with_opacity(0.16))
}
