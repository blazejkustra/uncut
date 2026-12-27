//! What a node does to its content as a whole: how it fades, casts shadows, glows, tilts and mixes.

use kurbo::{Affine, Point, Rect, Vec2};

use crate::draw::{Backdrop, Command, Geometry, Homography, Layer, Light, Shade, bounds_of};
use crate::node::{Blend, Fill, Node, NodeContent, Outline, Shadow, Tilt};
use crate::resolve::{Scene, SceneError, scale_of};
use crate::shapes::{box_geometry, outside};

/// More commands than this aren't checked for whether they touch.
const MOST_APART: usize = 64;
/// How far beyond its box the shadow of a box is cut out of, in sigmas.
const AROUND: f64 = 4.0;

/// The box of a node that casts a shadow like a sheet of paper.
struct Sheet {
    radii: [f64; 4],
    is_opaque: bool,
}

fn sheet_of(node: &Node) -> Option<Sheet> {
    let shape = match &node.content {
        NodeContent::Shape(shape) => shape,
        NodeContent::Flex(flex) => flex.panel.as_ref()?,
        _ => return None,
    };
    let (Outline::Rect { radii }, Some(fill)) = (&shape.outline, &shape.fill) else {
        return None;
    };
    Some(Sheet {
        radii: *radii,
        is_opaque: fill.is_opaque(),
    })
}

/// The shadow of a box, which needs no picture of its own. As in CSS nothing of it shows through
/// the box. False when the node casts another shadow.
pub(crate) fn add_box_shadow(
    node: &Node,
    size: [f64; 2],
    place: Affine,
    out: &mut Vec<Command>,
) -> bool {
    let (Some(shadow), Some(sheet)) = (&node.shadow, sheet_of(node)) else {
        return false;
    };
    let [radius, rest @ ..] = sheet.radii;
    if rest != [radius; 3] || size.contains(&0.0) {
        return false;
    }
    let area = Rect::new(0.0, 0.0, size[0], size[1]);
    let cast = area + Vec2::new(shadow.x, shadow.y);
    let sigma = shadow.blur / 2.0;
    let soft = Command::Soft {
        rect: cast,
        radius: radius.clamp(0.0, size[0].min(size[1]) / 2.0),
        sigma,
        color: shadow.color,
        place,
    };
    if sheet.is_opaque {
        out.push(soft);
        return true;
    }
    let reach = AROUND * sigma + 1.0;
    let around = cast.inflate(reach, reach).union(area.inflate(1.0, 1.0));
    let cut = outside(&box_geometry(area, sheet.radii), around);
    out.push(Command::Clip {
        geometry: Geometry::Path(cut.into()),
        place,
    });
    out.extend([soft, Command::Unclip]);
    true
}

/// A box of one colour with a blur, which needs no picture of its own either.
pub(crate) fn soft_box(node: &Node, size: [f64; 2], place: Affine) -> Option<Command> {
    let NodeContent::Shape(shape) = &node.content else {
        return None;
    };
    let is_plain = node.shadow.is_none()
        && node.glow.is_none()
        && node.backdrop_blur <= 0.0
        && node.blend == Blend::Normal
        && node.tilt.is_none()
        && shape.stroke.is_none();
    let (Outline::Rect { radii }, Some(Fill::Solid(color))) = (&shape.outline, &shape.fill) else {
        return None;
    };
    let is_even = radii.iter().all(|radius| *radius == radii[0]);
    (is_plain && is_even && is_uniform(place)).then(|| Command::Soft {
        rect: Rect::new(0.0, 0.0, size[0], size[1]),
        radius: radii[0].clamp(0.0, size[0].min(size[1]) / 2.0),
        sigma: node.blur,
        color: color.with_opacity(node.opacity),
        place,
    })
}

fn is_uniform(place: Affine) -> bool {
    let [a, b, c, d, ..] = place.as_coeffs();
    let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
    near(a, d) && near(b, -c)
}

/// Whether the node needs a picture of its own, apart from fading.
pub(crate) fn needs_layer(node: &Node, has_box_shadow: bool) -> bool {
    let has_mask = matches!(&node.content, NodeContent::Group { mask: Some(_), .. });
    has_mask
        || node.blur > 0.0
        || node.backdrop_blur > 0.0
        || node.blend != Blend::Normal
        || node.glow.is_some()
        || node.tilt.is_some()
        || node.shadow.is_some() && !has_box_shadow
}

/// The node's looks, in the pixels of its commands, which `place` leads to.
pub(crate) fn dress(
    node: &Node,
    layer: &mut Layer,
    place: Affine,
    has_box_shadow: bool,
    scene: &mut Scene,
) -> Result<(), SceneError> {
    let scale = scale_of(place);
    if node.blur > 0.0 {
        scene.count_blur()?;
        layer.blur = node.blur * scale;
    }
    if let Some(shadow) = node.shadow.filter(|_| !has_box_shadow) {
        scene.count_blur()?;
        layer.shadow = Some(shade_of(&shadow, place));
    }
    if let Some(glow) = node.glow {
        scene.count_blur()?;
        layer.glow = Some(Light {
            sigma: glow.blur / 2.0 * scale,
            color: glow.color,
            strength: glow.strength.max(0.0),
        });
    }
    Ok(())
}

fn shade_of(shadow: &Shadow, place: Affine) -> Shade {
    let shift = place * Point::new(shadow.x, shadow.y) - place * Point::ORIGIN;
    Shade {
        shift,
        sigma: shadow.blur / 2.0 * scale_of(place),
        color: shadow.color,
    }
}

pub(crate) fn backdrop_of(node: &Node, size: [f64; 2], place: Affine) -> Option<Backdrop> {
    (node.backdrop_blur > 0.0).then(|| Backdrop {
        sigma: node.backdrop_blur * scale_of(place),
        geometry: box_of(node, size),
        place,
    })
}

fn box_of(node: &Node, size: [f64; 2]) -> Geometry {
    let area = Rect::new(0.0, 0.0, size[0], size[1]);
    let radii = match &node.content {
        NodeContent::Shape(shape) if shape.outline == Outline::Ellipse => {
            [size[0].min(size[1]) / 2.0; 4]
        }
        NodeContent::Group {
            clip: Some(radius), ..
        } => [*radius; 4],
        _ => sheet_of(node).map_or([0.0; 4], |sheet| sheet.radii),
    };
    box_geometry(area, radii)
}

/// Turns the node's own pixels about its anchor, seen from in front of it.
pub(crate) fn tilted(tilt: &Tilt, anchor: [f64; 2], size: [f64; 2]) -> Homography {
    let pivot = Vec2::new(anchor[0] * size[0], anchor[1] * size[1]);
    let (sin_x, cos_x) = libm::sincos(tilt.x.to_radians());
    let (sin_y, cos_y) = libm::sincos(tilt.y.to_radians());
    let nearer = 1.0 / tilt.perspective;
    let across = {
        let [x, y, z] = [cos_y, sin_y * sin_x, -sin_y * cos_x];
        seen_from(pivot, [x, y, z], nearer)
    };
    let down = seen_from(pivot, [0.0, cos_x, sin_x], nearer);
    let start = [0, 1, 2].map(|row| {
        let still = [pivot.x, pivot.y, 1.0][row];
        still - across[row] * pivot.x - down[row] * pivot.y
    });
    Homography([across, down, start])
}

/// What a step in the flat adds, when its end lies at `x`, `y` and this far towards the viewer.
fn seen_from(pivot: Vec2, [x, y, z]: [f64; 3], nearer: f64) -> [f64; 3] {
    let w = -z * nearer;
    [x + pivot.x * w, y + pivot.y * w, w]
}

/// Commands that fade and blur as one.
pub(crate) fn together(commands: Vec<Command>, opacity: f64, blur: f64) -> Vec<Command> {
    if commands.is_empty() {
        return commands;
    }
    if blur > 0.0 {
        return vec![Command::Layer(Box::new(Layer {
            blur,
            opacity,
            ..Layer::of(commands)
        }))];
    }
    faded(commands, opacity)
}

/// Each on its own when none covers another, else as one picture.
pub(crate) fn faded(mut commands: Vec<Command>, opacity: f64) -> Vec<Command> {
    if opacity >= 1.0 || commands.is_empty() {
        return commands;
    }
    if are_apart(&commands) {
        for command in &mut commands {
            fade(command, opacity);
        }
        return commands;
    }
    vec![Command::Layer(Box::new(Layer {
        opacity,
        ..Layer::of(commands)
    }))]
}

fn are_apart(commands: &[Command]) -> bool {
    if commands.len() > MOST_APART || !commands.iter().all(fades_alone) {
        return false;
    }
    if commands.len() == 1 {
        return true;
    }
    let boxes: Vec<Rect> = commands.iter().filter_map(Command::bounds).collect();
    let covers = |(index, a): (usize, &Rect)| {
        boxes[..index].iter().any(|b| {
            let both = a.intersect(*b);
            both.width() > 0.0 && both.height() > 0.0
        })
    };
    !boxes.iter().enumerate().any(covers)
}

/// Letters that overlap would show through each other, and so would pieces.
fn fades_alone(command: &Command) -> bool {
    match command {
        Command::Letters { letters, .. } => letters.glyphs.len() <= 1,
        Command::Pieces { pieces, .. } => pieces.len() <= 1,
        Command::Layer(layer) => layer.backdrop.is_none(),
        _ => true,
    }
}

fn fade(command: &mut Command, by: f64) {
    match command {
        Command::Fill { paint, .. }
        | Command::Stroke { paint, .. }
        | Command::Letters { paint, .. } => paint.fill = paint.fill.faded(by),
        Command::Soft { color, .. } => *color = color.with_opacity(by),
        Command::Picture { opacity, .. }
        | Command::Drawing { opacity, .. }
        | Command::Shader { opacity, .. }
        | Command::Pieces { opacity, .. }
        | Command::Space { opacity, .. } => *opacity *= by,
        Command::Layer(layer) => layer.opacity *= by,
        Command::Clip { .. } | Command::Unclip => {}
    }
}

/// Whether anything is there to draw.
pub(crate) fn is_empty(commands: &[Command]) -> bool {
    bounds_of(commands).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilt_keeps_the_anchor_and_brings_an_edge_nearer() {
        let tilt = Tilt {
            x: 0.0,
            y: 40.0,
            perspective: 800.0,
        };
        let seen = tilted(&tilt, [0.5, 0.5], [400.0, 200.0]);
        let at = |x, y| seen.apply(Point::new(x, y)).expect("in sight");
        assert!((at(200.0, 100.0) - Point::new(200.0, 100.0)).hypot() < 1e-9);
        let left = at(0.0, 200.0).y - at(0.0, 0.0).y;
        let right = at(400.0, 200.0).y - at(400.0, 0.0).y;
        assert!(left > 200.0 && right < 200.0, "{left} {right}");
        let back = seen.inverse().expect("not from the side");
        let there = at(330.0, 20.0);
        assert!((back.apply(there).expect("there") - Point::new(330.0, 20.0)).hypot() < 1e-9);
    }

    #[test]
    fn a_tilt_about_the_level_axis_moves_the_top_back() {
        let tilt = Tilt {
            x: 40.0,
            y: 0.0,
            perspective: 800.0,
        };
        let seen = tilted(&tilt, [0.5, 0.5], [400.0, 200.0]);
        let at = |x, y| seen.apply(Point::new(x, y)).expect("in sight");
        let top = at(400.0, 0.0).x - at(0.0, 0.0).x;
        let bottom = at(400.0, 200.0).x - at(0.0, 200.0).x;
        assert!(top < 400.0 && bottom > 400.0, "{top} {bottom}");
    }
}
