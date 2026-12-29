use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;
use uncut_scene::Node;

use crate::glyphs::svg_color;
use crate::parts::{Css, Draw, border, drawing, ellipse, sheet, white};
use crate::words::{Words, baseline, natural_line};

const FRAME: Css = Css("#1C1C1F");
const BLACK: Css = Css("#000");
const DEVICES: [&str; 3] = ["phone", "android", "browser"];
/// How far the frame reaches over the edge of the footage, so that no gap shows.
const OVERLAP: f64 = 2.0;
const EDGE: f64 = 1.5;
/// Where the browser's dots are, and how white.
const DOTS: [(f64, f64); 3] = [(24.0, 0.22), (46.0, 0.16), (68.0, 0.12)];
const ADDRESS_SIZE: f64 = 14.0;

#[derive(Deserialize)]
struct Manifest {
    component: Block,
}

#[derive(Deserialize)]
struct Block {
    screens: HashMap<String, Device>,
}

#[derive(Deserialize)]
struct Device {
    size: Frame,
    screen: Screen,
}

#[derive(Deserialize)]
struct Frame {
    width: f64,
    height: f64,
}

/// Where the footage shows, in the pixels of the device's frame.
#[derive(Deserialize)]
struct Screen {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    #[serde(default)]
    radius: f64,
}

static SCREENS: LazyLock<HashMap<String, Device>> = LazyLock::new(|| {
    let manifest = include_str!("../../../../../spec/modules/builtin/component.device-frame.json");
    let manifest: Manifest =
        serde_json::from_str(manifest).expect("the app's own manifests are JSON");
    manifest.component.screens
});

pub fn draw(draw: &Draw) -> Node {
    let device = draw.props.one_of("device", &DEVICES);
    let Device { size, screen } = &SCREENS[device];
    let across = draw.w / size.width;
    let down = draw.h / size.height;
    let k = across.min(down);
    let [x, y] = [screen.x * across, screen.y * down];
    let hole = [
        x + OVERLAP * k,
        y + OVERLAP * k,
        screen.width * across - 2.0 * OVERLAP * k,
        screen.height * down - 2.0 * OVERLAP * k,
    ];
    let radius = match device {
        "phone" => 66.0,
        "android" => 46.0,
        _ => 16.0,
    };
    let mut parts = vec![
        bezel(draw, radius * k, hole, (screen.radius - OVERLAP) * k),
        border(draw.area(), radius * k, EDGE * k, white(0.14)),
    ];
    let middle = draw.w / 2.0;
    match device {
        "phone" => {
            let camera = [middle - 60.0 * k, y + 18.0 * k, 120.0 * k, 34.0 * k];
            parts.push(sheet(camera, 17.0 * k, BLACK.color()));
        }
        "android" => parts.push(ellipse(
            circle(middle, y + 28.0 * k, 13.0 * k),
            BLACK.color(),
        )),
        _ => parts.extend(address_bar(draw, k)),
    }
    draw.whole(parts)
}

fn circle(x: f64, y: f64, radius: f64) -> [f64; 4] {
    [x - radius, y - radius, 2.0 * radius, 2.0 * radius]
}

fn bezel(draw: &Draw, radius: f64, hole: [f64; 4], hole_radius: f64) -> Node {
    let outer = outline(draw.area(), radius);
    let hole = outline(hole, hole_radius);
    let color = svg_color(draw.color("color", FRAME).color());
    let (w, h) = (draw.w, draw.h);
    let markup = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><path d="{outer}{hole}" fill="{color}" fill-rule="evenodd"/></svg>"#
    );
    drawing(markup, draw.area())
}

fn outline([x, y, w, h]: [f64; 4], radius: f64) -> String {
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let (right, bottom) = (x + w, y + h);
    format!(
        "M{} {y}H{}A{r} {r} 0 0 1 {right} {}V{}A{r} {r} 0 0 1 {} {bottom}H{}A{r} {r} 0 0 1 {x} {}V{}A{r} {r} 0 0 1 {} {y}Z",
        x + r,
        right - r,
        y + r,
        bottom - r,
        right - r,
        x + r,
        bottom - r,
        y + r,
        x + r,
    )
}

fn address_bar(draw: &Draw, k: f64) -> Vec<Node> {
    let width = (draw.w * 0.5).min(640.0 * k);
    let left = (draw.w - width) / 2.0;
    let dots = DOTS.iter();
    let mut parts: Vec<Node> = dots
        .map(|(x, opacity)| ellipse(circle(x * k, 22.0 * k, 6.5 * k), white(*opacity)))
        .collect();
    parts.push(sheet(
        [left, 9.0 * k, width, 26.0 * k],
        13.0 * k,
        white(0.08),
    ));
    let url = draw.props.text("url");
    if !url.is_empty() {
        let size = ADDRESS_SIZE * k;
        let top = 27.0 * k - baseline(size, natural_line(size) / size);
        let words = Words::new(url, size, 400.0, white(0.6));
        parts.push(words.centred().wide(draw.w).at(0.0, top));
    }
    parts
}
