//! A decoded picture, scaled, turned and coloured in two draws.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use uncut_media::{Alpha, Frame, PixelLayout, Rotation};
use uncut_scene::kurbo::Rect;
use wgpu::TextureView;

use crate::colour::{Reading, Tone};
use crate::cover::Cover;
use crate::passes::{Area, Before, Blend, Draw, Program};
use crate::target::Planes;
use crate::textures::{WORKING, stepped};
use crate::workshop::Workshop;

/// How far the bicubic curve reaches, in pixels of the larger picture.
const REACH: f64 = 2.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Values {
    cover: Cover,
    rows: [[f32; 4]; 3],
    content: [f32; 4],
    shown: [f32; 2],
    corner: [f32; 2],
    planes: u32,
    turns: u32,
    has_alpha: u32,
    is_premultiplied: u32,
    tone: u32,
    rest: [u32; 3],
}

/// A decoded picture on the GPU, and how it is read.
#[derive(Clone)]
pub(crate) struct Footage {
    pub planes: Arc<Planes>,
    pub reading: Reading,
    pub rotation: Rotation,
    pub alpha: Alpha,
}

impl Footage {
    pub fn new(planes: Arc<Planes>, frame: &Frame) -> Self {
        Self {
            planes,
            reading: Reading::of(frame),
            rotation: frame.rotation,
            alpha: frame.alpha,
        }
    }

    /// The picture's size when it stands upright.
    pub fn shown(&self) -> (u32, u32) {
        let (width, height) = self.planes.size;
        if self.rotation.swaps_sides() {
            (height, width)
        } else {
            (width, height)
        }
    }
}

/// Where footage goes.
pub(crate) struct Place<'a> {
    pub to: &'a TextureView,
    /// The pixels of the target that may change.
    pub area: Area,
    /// The canvas pixel of the target's first pixel.
    pub corner: (f64, f64),
    pub before: Before,
    /// Where the whole picture lands, in pixels of the canvas texture.
    pub content: Rect,
    pub cover: Cover,
}

pub(crate) fn draw(shop: &mut Workshop, footage: &Footage, place: &Place) {
    let [x, y, width, height] = place.area;
    if width == 0 || height == 0 || place.content.is_zero_area() {
        return;
    }
    let shown = footage.shown();
    let left = place.corner.0 + f64::from(x);
    let top = place.corner.1 + f64::from(y);
    let rows = rows_for(place.content, shown.1, top, top + f64::from(height));
    let reading = footage.reading;
    let values = Values {
        cover: place.cover.starting_at(place.corner),
        rows: reading.rows,
        content: [
            place.content.x0,
            place.content.y0,
            place.content.width(),
            place.content.height(),
        ]
        .map(|value| value as f32),
        shown: [shown.0 as f32, shown.1 as f32],
        corner: [left as f32, rows.0 as f32],
        planes: planes_of(footage.planes.layout),
        turns: footage.rotation.degrees() / 90,
        has_alpha: u32::from(footage.alpha != Alpha::Opaque),
        is_premultiplied: u32::from(footage.alpha == Alpha::Premultiplied),
        tone: match reading.tone {
            Tone::Keep => 0,
            Tone::SmpteC => 1,
            Tone::Hdr(_) => 2,
        },
        rest: [0; 3],
    };
    let count = rows.1 - rows.0;
    let between = shop.lend((stepped(width), stepped(count)));
    let pictures: Vec<&TextureView> = footage.planes.views.iter().collect();
    shop.draw(&Draw {
        program: Program::FootageAcross,
        values: &values,
        pictures: &pictures,
        volume: None,
        to: &between.view,
        format: WORKING,
        area: [0, 0, width, count],
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
    let table = match reading.tone {
        Tone::Hdr(hdr) => Some(shop.tables.of(&shop.gpu, hdr)),
        Tone::Keep | Tone::SmpteC => None,
    };
    shop.draw(&Draw {
        program: Program::FootageOnto,
        values: &values,
        pictures: &[&between.view],
        volume: table.as_ref(),
        to: place.to,
        format: WORKING,
        area: place.area,
        before: place.before,
        blend: Blend::Over,
    });
}

/// The first and the last row of the picture that these canvas rows are made of, the last one not
/// included.
fn rows_for(content: Rect, count: u32, top: f64, bottom: f64) -> (u32, u32) {
    let ratio = f64::from(count) / content.height();
    let reach = REACH * ratio.max(1.0) + 1.0;
    let most = f64::from(count);
    let first = ((top - content.y0) * ratio - reach).floor();
    let last = ((bottom - content.y0) * ratio + reach).ceil();
    let first = first.clamp(0.0, most - 1.0);
    (first as u32, last.clamp(first + 1.0, most) as u32)
}

fn planes_of(layout: PixelLayout) -> u32 {
    match layout {
        PixelLayout::Rgba8 | PixelLayout::Rgba16Float => 1,
        PixelLayout::Nv12 | PixelLayout::P010 => 2,
        PixelLayout::I420 | PixelLayout::I420P10 => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_rows_that_are_seen_are_read() {
        let content = Rect::new(0.0, -540.0, 1920.0, 1620.0);
        let (first, last) = rows_for(content, 2160, 0.0, 1080.0);
        assert!((530..540).contains(&first), "{first}");
        assert!((1620..1630).contains(&last), "{last}");
        assert_eq!(rows_for(content, 2160, -540.0, 1620.0), (0, 2160));
    }

    #[test]
    fn a_picture_that_is_out_of_sight_still_has_a_row() {
        let content = Rect::new(0.0, 5000.0, 100.0, 5100.0);
        assert_eq!(rows_for(content, 100, 0.0, 100.0), (0, 1));
    }
}
