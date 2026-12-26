use bytemuck::{Pod, Zeroable};
use uncut_scene::kurbo::{Affine, Rect};
use uncut_scene::{Fill, MAX_STOPS, Paint, Stop};

use super::region::{Region, region};
use crate::passes::{Before, Blend, Draw, Program};
use crate::textures::WORKING;
use crate::workshop::Workshop;

const LINEAR: u32 = 0;
const RADIAL: u32 = 1;
const CONIC: u32 = 2;
const SMALLEST: f64 = 1e-6;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Values {
    to_shape: [f32; 4],
    shift: [f32; 2],
    kind: u32,
    count: u32,
    area: [f32; 4],
    center: [f32; 2],
    radius: [f32; 2],
    angle: f32,
    rest: [f32; 3],
    offsets: [f32; MAX_STOPS],
    colours: [[f32; 4]; MAX_STOPS],
}

struct Shape<'a> {
    kind: u32,
    center: [f64; 2],
    radius: [f64; 2],
    angle: f64,
    stops: &'a [Stop],
}

impl<'a> Shape<'a> {
    fn of(fill: &'a Fill) -> Option<Self> {
        let round = [1.0, 1.0];
        let shape = |kind, center, radius, angle, stops| Self {
            kind,
            center,
            radius,
            angle,
            stops,
        };
        Some(match fill {
            Fill::Solid(_) => return None,
            Fill::Linear { angle, stops } => shape(LINEAR, [0.5, 0.5], round, *angle, stops),
            Fill::Radial {
                center,
                radius,
                stops,
            } => shape(RADIAL, *center, *radius, 0.0, stops),
            Fill::Conic {
                center,
                angle,
                stops,
            } => shape(CONIC, *center, round, *angle, stops),
        })
    }
}

/// The gradient over `bounds`, 16 bits per channel, so that dark ones have no bands. None for a
/// single colour, or where nothing of it is seen. `place` leads from the shape's pixels to the canvas.
pub(super) fn draw(
    shop: &mut Workshop,
    paint: &Paint,
    place: Affine,
    bounds: Rect,
    most: Rect,
) -> Option<Region> {
    let shape = Shape::of(&paint.fill)?;
    let region = region(shop, bounds, most)?;
    let [a, b, c, d, e, f] = (place.inverse() * region.to_canvas())
        .as_coeffs()
        .map(|value| value as f32);
    let area = paint.area;
    let count = shape.stops.len().min(MAX_STOPS);
    let mut values = Values {
        to_shape: [a, b, c, d],
        shift: [e, f],
        kind: shape.kind,
        count: count as u32,
        area: [
            area.x0,
            area.y0,
            area.width().max(SMALLEST),
            area.height().max(SMALLEST),
        ]
        .map(|value| value as f32),
        center: shape.center.map(|value| value as f32),
        radius: shape.radius.map(|value| value.max(SMALLEST) as f32),
        angle: shape.angle.rem_euclid(360.0).to_radians() as f32,
        ..Values::zeroed()
    };
    for (index, (offset, color)) in shape.stops.iter().take(count).enumerate() {
        values.offsets[index] = *offset;
        values.colours[index] = color.premultiplied();
    }
    let (width, height) = region.sheet.size;
    shop.draw(&Draw {
        program: Program::Gradient,
        values: &values,
        pictures: &[],
        volume: None,
        to: &region.sheet.view,
        format: WORKING,
        area: [0, 0, width, height],
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
    Some(region)
}
