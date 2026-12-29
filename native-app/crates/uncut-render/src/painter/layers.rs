//! Commands that become one picture before they join the rest: blurred, with a shadow, tilted, mixed.

use bytemuck::{Pod, Zeroable};
use uncut_scene::kurbo::{Affine, Rect};
use uncut_scene::{
    BLUR_REACH, Backdrop, Blend as Mixing, Homography, Layer, STEM_ROOM, corners_of, scale_of,
};
use vello_gpu::peniko::ImageQuality;

use super::region::{Region, region};
use super::{Canvas, Lookup, Painter, cut};
use crate::RenderError;
use crate::cover::Cover;
use crate::passes::{Before, Blend, Draw, Program};
use crate::textures::{Sheet, WORKING};
use crate::workshop::Workshop;

/// Of a flat picture that is seen tilted. What is nearer than its flat size is drawn larger.
const LONGEST_FLAT: f64 = 4096.0;
const MOST_ENLARGED: f64 = 4.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DressValues {
    shadow: [f32; 4],
    glow: [f32; 4],
    shift: [f32; 2],
    strength: f32,
    is_light: u32,
    corner: [f32; 2],
    opacity: f32,
    mode: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TiltValues {
    x: [f32; 4],
    y: [f32; 4],
    start: [f32; 4],
}

impl Painter {
    pub(super) fn add_layer(
        &mut self,
        shop: &mut Workshop,
        layer: &Layer,
        lookup: &Lookup,
        base: Affine,
        canvas: &mut Canvas,
    ) -> Result<(), RenderError> {
        if let Some(backdrop) = &layer.backdrop {
            self.add_backdrop(shop, backdrop, layer.opacity, base, canvas)?;
        }
        let finished = match &layer.tilt {
            Some(tilt) => self.tilted(shop, layer, tilt, lookup, base, canvas.area)?,
            None => self.dressed(shop, layer, lookup, base, canvas.area)?,
        };
        let Some(finished) = finished else {
            return Ok(());
        };
        match mode_of(layer.blend) {
            Some(mode) => self.mix(shop, &finished, mode, layer.opacity, canvas),
            None => {
                self.lay_region(canvas, &finished, layer.opacity);
                Ok(())
            }
        }
    }

    /// The commands with everything that happens to them before they are tilted.
    fn dressed(
        &mut self,
        shop: &mut Workshop,
        layer: &Layer,
        lookup: &Lookup,
        base: Affine,
        most: Rect,
    ) -> Result<Option<Region>, RenderError> {
        let Some(bounds) = layer.flat_bounds() else {
            return Ok(None);
        };
        let scale = scale_of(base);
        let reach = layer.reach() * scale;
        let bounds = base.transform_rect_bbox(bounds.inflate(STEM_ROOM, STEM_ROOM));
        let Some(region) = region(shop, bounds, most.inflate(reach, reach)) else {
            return Ok(None);
        };
        self.paint_region(shop, &layer.commands, lookup, base, &region)?;
        let mut sheet = region.sheet.clone();
        if let Some(mask) = &layer.mask {
            let shown = Region {
                sheet: shop.lend(sheet.size),
                ..region
            };
            self.paint_region(shop, mask, lookup, base, &shown)?;
            let values = DressValues::zeroed();
            sheet = dress_pass(shop, Program::Mask, &values, &[&sheet, &shown.sheet]);
        }
        if layer.blur > 0.0 {
            sheet = shop.blurred(&sheet, layer.blur * scale);
        }
        let is_light = layer.blend == Mixing::Add;
        if layer.shadow.is_some() || layer.glow.is_some() || is_light {
            sheet = with_surroundings(shop, layer, &sheet, scale, base);
        }
        Ok(Some(Region { sheet, ..region }))
    }

    fn tilted(
        &mut self,
        shop: &mut Workshop,
        layer: &Layer,
        tilt: &Homography,
        lookup: &Lookup,
        base: Affine,
        most: Rect,
    ) -> Result<Option<Region>, RenderError> {
        let Some(bounds) = layer.flat_bounds() else {
            return Ok(None);
        };
        let seen = tilt.then(base);
        let corners = corners_of(bounds).into_iter().chain([bounds.center()]);
        let growth = corners
            .map(|point| seen.growth_at(point))
            .fold(0.0, f64::max);
        let longest = bounds.width().max(bounds.height()).max(1.0);
        let scale = growth
            .min(MOST_ENLARGED * scale_of(base))
            .min(LONGEST_FLAT / longest);
        if scale <= 0.0 {
            return Ok(None);
        }
        let everything = bounds.inflate(longest, longest);
        let everything = Affine::scale(scale).transform_rect_bbox(everything);
        let flat = self.dressed(shop, layer, lookup, Affine::scale(scale), everything)?;
        let Some(flat) = flat else {
            return Ok(None);
        };
        let seen = seen.of_scaled(scale);
        let Some(region) = region(shop, seen.bounds(flat.area()), most) else {
            return Ok(None);
        };
        let to_flat = seen.then(region.to_canvas().inverse()).inverse();
        let Some(to_flat) = to_flat else {
            return Ok(None);
        };
        seen_through(shop, &flat, &to_flat, &region);
        Ok(Some(region))
    }

    /// What is there already, blurred, in the shape of the node.
    fn add_backdrop(
        &mut self,
        shop: &mut Workshop,
        backdrop: &Backdrop,
        opacity: f64,
        base: Affine,
        canvas: &mut Canvas,
    ) -> Result<(), RenderError> {
        let place = base * backdrop.place;
        let bounds = place.transform_rect_bbox(backdrop.geometry.bounds());
        let sigma = backdrop.sigma * scale_of(base);
        let reach = BLUR_REACH * sigma;
        self.flush(shop, canvas)?;
        let Some(behind) = region(shop, bounds.inflate(reach, reach), canvas.area) else {
            return Ok(());
        };
        copy(shop, &canvas.region, &behind);
        let soft = Region {
            sheet: shop.blurred(&behind.sheet, sigma),
            ..behind
        };
        cut(
            &mut canvas.scene,
            &backdrop.geometry,
            canvas.from_canvas * place,
        );
        self.lay_region(canvas, &soft, opacity);
        canvas.scene.pop_clip();
        Ok(())
    }

    fn mix(
        &mut self,
        shop: &mut Workshop,
        above: &Region,
        mode: u32,
        opacity: f64,
        canvas: &mut Canvas,
    ) -> Result<(), RenderError> {
        let above = self.clipped(shop, above, canvas)?;
        self.flush(shop, canvas)?;
        let below = Region {
            sheet: shop.lend(above.sheet.size),
            ..above
        };
        copy(shop, &canvas.region, &below);
        let target = &canvas.region;
        let corner = (
            above.corner.0 - target.corner.0,
            above.corner.1 - target.corner.1,
        );
        let values = DressValues {
            corner: [corner.0 as f32, corner.1 as f32],
            opacity: opacity as f32,
            mode,
            ..DressValues::zeroed()
        };
        let (x, y) = (corner.0 as u32, corner.1 as u32);
        let (width, height) = above.sheet.size;
        shop.draw(&Draw {
            program: Program::Mix,
            values: &values,
            pictures: &[&below.sheet.view, &above.sheet.view],
            volume: None,
            to: &target.sheet.view,
            format: WORKING,
            area: [
                x,
                y,
                width.min(target.sheet.size.0 - x),
                height.min(target.sheet.size.1 - y),
            ],
            before: Before::Keep,
            blend: Blend::Replace,
        });
        Ok(())
    }

    /// The picture as the open clips of the canvas cut it.
    fn clipped(
        &mut self,
        shop: &mut Workshop,
        picture: &Region,
        canvas: &Canvas,
    ) -> Result<Region, RenderError> {
        if canvas.clips.is_empty() {
            return Ok(picture.clone());
        }
        let from_canvas = picture.to_canvas().inverse();
        let mut inner = Canvas {
            region: Region {
                sheet: shop.lend(picture.sheet.size),
                ..*picture
            },
            scene: self.scene(picture.sheet.size)?,
            is_begun: false,
            clips: Vec::new(),
            bindings: Default::default(),
            base: from_canvas * canvas.region.to_canvas() * canvas.base,
            from_canvas,
            area: picture.area(),
        };
        for (geometry, place) in &canvas.clips {
            cut(&mut inner.scene, geometry, inner.base * *place);
        }
        inner.clips.clone_from(&canvas.clips);
        let image = self.image(&mut inner, &picture.sheet.view, ImageQuality::Low, 1.0);
        inner.scene.set_paint(image);
        inner.scene.reset_paint_transform();
        inner.scene.set_transform(Affine::IDENTITY);
        let (width, height) = picture.sheet.size;
        inner
            .scene
            .fill_rect(&Rect::new(0.0, 0.0, width.into(), height.into()));
        self.flush(shop, &mut inner)?;
        for _ in &inner.clips {
            inner.scene.pop_clip();
        }
        self.spare.push(inner.scene);
        Ok(inner.region)
    }
}

/// Draws a flat picture onto a region. `to_flat` leads from the region's pixels to the canvas pixels
/// of the picture.
pub(crate) fn seen_through(
    shop: &mut Workshop,
    flat: &Region,
    Homography([x, y, start]): &Homography,
    region: &Region,
) {
    let (left, top) = flat.corner;
    let row = |[a, b, w]: &[f64; 3]| [(a - left * w) as f32, (b - top * w) as f32, *w as f32, 0.0];
    let values = TiltValues {
        x: row(x),
        y: row(y),
        start: row(start),
    };
    let (width, height) = region.sheet.size;
    shop.draw(&Draw {
        program: Program::Tilt,
        values: &values,
        pictures: &[&flat.sheet.view],
        volume: None,
        to: &region.sheet.view,
        format: WORKING,
        area: [0, 0, width, height],
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
}

/// None for what a plain draw does. The numbers are those of `mixture` in dress.wgsl.
fn mode_of(blend: Mixing) -> Option<u32> {
    Some(match blend {
        Mixing::Normal | Mixing::Add => return None,
        Mixing::Multiply => 1,
        Mixing::Screen => 2,
        Mixing::Overlay => 3,
        Mixing::Darken => 4,
        Mixing::Lighten => 5,
        Mixing::Difference => 6,
        Mixing::SoftLight => 7,
        Mixing::HardLight => 8,
    })
}

fn with_surroundings(
    shop: &mut Workshop,
    layer: &Layer,
    sheet: &Sheet,
    scale: f64,
    base: Affine,
) -> Sheet {
    let mut values = DressValues {
        is_light: (layer.blend == Mixing::Add).into(),
        ..DressValues::zeroed()
    };
    let mut cast = sheet.clone();
    if let Some(shadow) = &layer.shadow {
        let [a, b, c, d, ..] = base.as_coeffs();
        let shift = [
            a * shadow.shift.x + c * shadow.shift.y,
            b * shadow.shift.x + d * shadow.shift.y,
        ];
        values.shadow = shadow.color.0;
        values.shift = shift.map(|way| way as f32);
        cast = softened(shop, sheet, shadow.sigma * scale);
    }
    let mut around = sheet.clone();
    if let Some(glow) = &layer.glow {
        let [r, g, b, a] = glow.color.map_or([0.0, 0.0, 0.0, 1.0], |color| color.0);
        let is_coloured = f32::from(u8::from(glow.color.is_some()));
        values.glow = [r, g, b, is_coloured];
        values.strength = glow.strength as f32 * a;
        around = softened(shop, sheet, glow.sigma * scale);
    }
    dress_pass(shop, Program::Dress, &values, &[sheet, &cast, &around])
}

fn softened(shop: &mut Workshop, sheet: &Sheet, sigma: f64) -> Sheet {
    if sigma > super::LEAST_SIGMA {
        shop.blurred(sheet, sigma)
    } else {
        sheet.clone()
    }
}

fn dress_pass(
    shop: &mut Workshop,
    program: Program,
    values: &DressValues,
    pictures: &[&Sheet],
) -> Sheet {
    let size = pictures[0].size;
    let to = shop.lend(size);
    let views: Vec<_> = pictures.iter().map(|sheet| &sheet.view).collect();
    shop.draw(&Draw {
        program,
        values,
        pictures: &views,
        volume: None,
        to: &to.view,
        format: WORKING,
        area: [0, 0, size.0, size.1],
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
    to
}

/// The part of one region that another one stands for.
fn copy(shop: &mut Workshop, from: &Region, to: &Region) {
    let cover = Cover::of(from.area(), 1.0);
    crate::compositor::lay_into(shop, to, from, cover, (Before::EMPTY, Blend::Replace));
}
