use uncut_scene::Node;

use crate::parts::{Css, Draw, clipped, sheet};

const TRACK: Css = Css("#FFFFFF33");

pub fn draw(draw: &Draw) -> Node {
    let radius = draw.props.number("radius", draw.h / 2.0);
    let radius = radius.min(draw.h / 2.0).max(0.0);
    let bar = draw.color("color", draw.accent()).color();
    let track = draw.color("track", TRACK).color();
    let filled = [0.0, 0.0, draw.w * share(draw), draw.h];
    let bars = vec![sheet(draw.area(), 0.0, track), sheet(filled, radius, bar)];
    clipped(draw.area(), radius, bars)
}

/// How full it is.
fn share(draw: &Draw) -> f64 {
    let value = draw.props.number("value", 100.0).clamp(0.0, 100.0) / 100.0;
    if !draw.props.is("animate") {
        return value;
    }
    value * (draw.local / (draw.duration - 1.0).max(1.0)).clamp(0.0, 1.0)
}
