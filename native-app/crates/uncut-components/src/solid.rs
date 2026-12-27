//! The colour ground, `component.solid`.

use uncut_core::Visual;
use uncut_model::{Object, Project};
use uncut_scene::{Color, Fill, Node, Stop};

use crate::parts::{Posed, drawing};
use crate::theme::ThemeStyle;

const DOWN: f64 = 180.0;
/// The side of a tile of film grain, in canvas pixels.
const GRAIN: f64 = 240.0;
/// What the noise is multiplied by at full grain on a colour that shows it best.
const STRONGEST: f64 = 1.4;
/// The share of that which even black and white show.
const FAINTEST: f64 = 0.3;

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
    let fill = fill(props, theme, [width, height]);
    let light = f64::from(fill.luma()).clamp(0.0, 1.0);
    let ground = Node::rect(fill).at(x, y, width, height);
    let noise = props.and_then(|props| props.get("noise"));
    let noise = noise.and_then(|noise| noise.as_f64()).unwrap_or(0.0);
    if noise <= 0.0 {
        return ground;
    }
    let specks = grain(noise.min(1.0), light, [width, height]);
    let children = vec![ground.moved(-x, -y), specks];
    Node::group(children).at(x, y, width, height)
}

/// Film grain in tiles, the same on every frame: as many light specks as dark ones, so that a ground
/// this light stays as light as it was. Browsers count the places of its noise from one.
fn grain(amount: f64, light: f64, [w, h]: [f64; 2]) -> Node {
    let strength = (1.0 - libm::exp(-3.0 * light)) * (1.0 - 0.85 * light);
    let step = STRONGEST * amount * strength.max(FAINTEST);
    let lighter = step / (1.0 - light).max(step);
    let darker = step / light.max(step);
    let specks = |id: &str, colour: u8, slope: f64| {
        format!(
            r##"<filter id="{id}"><feTurbulence type="fractalNoise" baseFrequency="0.85" numOctaves="3" stitchTiles="stitch"/><feOffset dx="-1" dy="-1"/><feColorMatrix values="0 0 0 0 {colour} 0 0 0 0 {colour} 0 0 0 0 {colour} 0 0 0 {slope} {}"/></filter>"##,
            slope / -2.0
        )
    };
    let markup = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">
{}{}
<pattern id="p" width="{GRAIN}" height="{GRAIN}" patternUnits="userSpaceOnUse"><rect width="{GRAIN}" height="{GRAIN}" filter="url(#l)"/><rect width="{GRAIN}" height="{GRAIN}" filter="url(#d)"/></pattern>
<rect width="{w}" height="{h}" fill="url(#p)"/></svg>"##,
        specks("l", 1, lighter),
        specks("d", 0, -darker),
    );
    drawing(markup, [0.0, 0.0, w, h])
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
