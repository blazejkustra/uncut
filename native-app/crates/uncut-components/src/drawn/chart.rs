use serde_json::Value;
use uncut_scene::{Color, Fill, Node, Outline, Shape};

use crate::parts::{Draw, Posed, number_label, sheet, text_in};
use crate::words::Words;

struct Bar<'a> {
    label: &'a str,
    value: f64,
    has_accent: bool,
}

pub fn draw(draw: &Draw) -> Node {
    let bars: Vec<Bar> = draw.props.list("bars").iter().filter_map(bar_of).collect();
    let k = draw.against(1000.0, 600.0);
    let (value_size, label_size) = (34.0 * k, 28.0 * k);
    let top = value_size * 1.7;
    let room = (draw.h - top - label_size * 2.1).max(1.0);
    let floor = top + room;
    let slot = draw.w / bars.len().max(1) as f64;
    let width = (slot * 0.56).min(150.0 * k);
    let most = most_of(draw, &bars);
    let mute = draw.mute().color();
    let unit = draw.props.text("unit");
    let mut parts = Vec::new();
    for (index, bar) in bars.iter().enumerate() {
        let least = if bar.value > 0.0 { 2.0 * k } else { 0.0 };
        let height = (bar.value.min(most) / most * room).max(least);
        let left = index as f64 * slot;
        let color = if bar.has_accent {
            draw.accent().color()
        } else {
            mute
        };
        let area = [left + (slot - width) / 2.0, floor - height, width, height];
        parts.push(column(area, 6.0 * k, color));
        let line = |text: String, size: f64, weight: f64, color: Color| {
            Words::new(text, size, weight, color)
                .line_height(1.2)
                .centred()
                .wide(slot)
        };
        let value = number_label(bar.value) + unit;
        let value = line(value, value_size, 600.0, draw.fg().color());
        parts.push(value.at(left, floor - height - value_size * 1.45));
        let label = line(bar.label.to_owned(), label_size, 500.0, mute);
        parts.push(label.cut_off().at(left, floor + label_size * 0.6));
    }
    let axis = sheet([0.0, floor, draw.w, (2.0 * k).max(1.0)], 0.0, mute);
    parts.push(axis.faded(0.5));
    draw.whole(parts)
}

fn bar_of(value: &Value) -> Option<Bar<'_>> {
    Some(Bar {
        value: value.get("value")?.as_f64()?.max(0.0),
        label: text_in(value, "label"),
        has_accent: value.get("accent") == Some(&Value::Bool(true)),
    })
}

fn most_of(draw: &Draw, bars: &[Bar]) -> f64 {
    let own = draw.props.number("max", 0.0);
    if own > 0.0 {
        return own;
    }
    bars.iter().map(|bar| bar.value).fold(1e-9, f64::max)
}

/// Round at the top only.
fn column([x, y, w, h]: [f64; 4], radius: f64, color: Color) -> Node {
    let radius = radius.min(w / 2.0).min(h);
    let outline = Outline::Rect {
        radii: [radius, radius, 0.0, 0.0],
    };
    Node::shape(Shape::new(outline).filled(Fill::Solid(color))).at(x, y, w, h)
}
