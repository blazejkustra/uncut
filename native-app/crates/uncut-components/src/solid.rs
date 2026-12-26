//! The colour ground, `component.solid`.

use uncut_core::Visual;
use uncut_model::{Object, Project};
use uncut_scene::{Color, Fill, Node, Stop};

use crate::theme::ThemeStyle;

const DOWN: f64 = 180.0;

pub fn solid_node(visual: &Visual, project: &Project, theme: &ThemeStyle) -> Node {
    let (width, height) = (project.canvas.width, project.canvas.height);
    let [x, y, width, height] = match &visual.clip_box {
        Some(clip_box) => {
            let area = clip_box.area;
            [area.x, area.y, area.w, area.h]
        }
        None => [0.0, 0.0, width, height],
    };
    let props = visual.item.props.as_ref();
    Node::rect(fill(props, theme, [width, height])).at(x, y, width, height)
}

fn fill(props: Option<&Object>, theme: &ThemeStyle, [width, height]: [f64; 2]) -> Fill {
    let prop = |name: &str| props.and_then(|props| props.get(name));
    let named = |name: &str| prop(name).and_then(|value| value.as_str());
    let from = theme.token_or_default(named("color"), "bg");
    if prop("to").is_none() {
        return Fill::Solid(from);
    }
    let other = |name: &str| named(name).map_or(from, |value| theme.color_or(Some(value), from));
    let colors: Vec<Color> = if prop("via").is_some() {
        vec![from, other("via"), other("to")]
    } else {
        vec![from, other("to")]
    };
    let last = (colors.len() - 1) as f32;
    let stops: Vec<Stop> = colors
        .into_iter()
        .enumerate()
        .map(|(index, color)| (index as f32 / last, color))
        .collect();
    if named("gradient") == Some("radial") {
        // A circle that reaches the corners.
        let radius = libm::hypot(width, height) / 2.0;
        return Fill::Radial {
            center: [0.5, 0.5],
            radius: [radius / width, radius / height],
            stops,
        };
    }
    let angle = prop("angle").and_then(|angle| angle.as_f64());
    Fill::Linear {
        angle: angle.unwrap_or(DOWN),
        stops,
    }
}
