//! Shaders that a graphic brings along, for the pixels of one box.

use std::hash::{DefaultHasher, Hash, Hasher};

use bytemuck::{Pod, Zeroable};
use uncut_scene::kurbo::{Affine, Rect};
use uncut_scene::{Shader, scale_of};

use super::region::{Region, region};
use crate::RenderError;
use crate::ground::whole;
use crate::passes::{Before, Blend, Draw};
use crate::programs;
use crate::textures::WORKING;
use crate::workshop::Workshop;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Values {
    to_box: [f32; 4],
    shift: [f32; 2],
    size: [f32; 2],
    seconds: f32,
    rest: [f32; 3],
    params: [f32; programs::MOST_PARAMS],
}

/// Drawn this many times finer at most, as a power of two.
const MOST_HALVINGS: f64 = 3.0;

/// The colours over the box, as far as they are seen. `place` leads from the box to the canvas
/// texture.
pub(super) fn draw(
    shop: &mut Workshop,
    shader: &Shader,
    [width, height]: [f64; 2],
    place: Affine,
    most: Rect,
) -> Result<Option<Region>, RenderError> {
    if width <= 0.0 || height <= 0.0 || place.determinant() == 0.0 {
        return Ok(None);
    }
    let bounds = place.transform_rect_bbox(Rect::new(0.0, 0.0, width, height));
    let Some(region) = region(shop, bounds, most) else {
        return Ok(None);
    };
    let mut hasher = DefaultHasher::new();
    shader.wgsl.hash(&mut hasher);
    let program = shop
        .passes
        .learn(hasher.finish(), || programs::node_module(&shader.wgsl))?;
    let halvings = halvings_to(scale_of(place));
    let (across, down) = region.sheet.size;
    let fine = shop.lend((across << halvings, down << halvings));
    let shrink = Affine::scale(1.0 / f64::from(1_u32 << halvings));
    let to_box = (place.inverse() * region.to_canvas() * shrink).as_coeffs();
    let [a, b, c, d, e, f] = to_box.map(|value| value as f32);
    let mut values = Values {
        to_box: [a, b, c, d],
        shift: [e, f],
        size: [width as f32, height as f32],
        seconds: shader.seconds as f32,
        ..Values::zeroed()
    };
    for (slot, param) in values.params.iter_mut().zip(&shader.params) {
        *slot = *param;
    }
    shop.draw(&Draw {
        program,
        values: &values,
        pictures: &[],
        volume: None,
        to: &fine.view,
        format: WORKING,
        area: whole(&fine),
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
    Ok(Some(Region {
        sheet: shop.halved(&fine, halvings),
        ..region
    }))
}

/// Shaders count in the pixels of their box. Where a small viewer shows fewer, thin lines and dots
/// would beat with its own pixels.
fn halvings_to(scale: f64) -> u32 {
    (-libm::log2(scale)).ceil().clamp(0.0, MOST_HALVINGS) as u32
}
