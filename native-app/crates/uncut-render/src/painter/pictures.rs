//! Pictures inside a drawing: decoded frames, letters that are pictures, and SVG files.

use std::collections::HashMap;
use std::sync::Arc;

use resvg::tiny_skia::{Pixmap, Transform};
use smallvec::smallvec;
use uncut_media::{Alpha, Colour, PixelLayout, Rotation};
use uncut_scene::kurbo::{Affine, Rect, Size, Vec2};
use uncut_scene::{Bitmap, Drawing, Fit, scale_of};
use wgpu::{TextureFormat, TextureUsages, TextureView};

use crate::colour::Reading;
use crate::cover::Cover;
use crate::footage::{self, Footage};
use crate::passes::Before;
use crate::target::Planes;
use crate::textures::{Sheet, extent};
use crate::workshop::Workshop;

/// No picture in a drawing is made larger than this, whatever its scale.
const LONGEST: f64 = 8192.0;
const MOST_KEPT: usize = 256;

/// A texture and the part of the drawing's own pixels it covers.
pub(super) struct Patch {
    pub view: TextureView,
    /// From the texture's pixels to the drawing's.
    pub place: Affine,
    pub covers: Rect,
}

/// The address of a drawing, and the size it was turned into pixels at.
type DrawingKey = (usize, (u32, u32));

/// Bitmaps and SVG files that were already turned into textures.
#[derive(Default)]
pub(super) struct Rasters {
    bitmaps: HashMap<usize, (Arc<Bitmap>, Footage)>,
    drawings: HashMap<DrawingKey, (Arc<Drawing>, TextureView)>,
}

impl Rasters {
    pub fn clear(&mut self) {
        self.bitmaps.clear();
        self.drawings.clear();
    }

    pub fn bitmap(&mut self, shop: &Workshop, bitmap: &Arc<Bitmap>) -> Footage {
        if self.bitmaps.len() >= MOST_KEPT {
            self.bitmaps.clear();
        }
        let key = Arc::as_ptr(bitmap).addr();
        let (_, footage) = self.bitmaps.entry(key).or_insert_with(|| {
            let planes = Planes {
                layout: PixelLayout::Rgba8,
                size: bitmap.size,
                views: smallvec![upload(shop, bitmap.size, &bitmap.rgba)],
                keep: None,
            };
            let footage = Footage {
                planes: Arc::new(planes),
                reading: Reading::new(Colour::SRGB, PixelLayout::Rgba8, bitmap.size.1),
                rotation: Rotation::None,
                alpha: Alpha::Premultiplied,
                mastering_peak: None,
            };
            (Arc::clone(bitmap), footage)
        });
        footage.clone()
    }

    /// The file at the size it is seen at. None when there is nothing of it to see.
    pub fn drawing(
        &mut self,
        shop: &Workshop,
        drawing: &Arc<Drawing>,
        place: Affine,
    ) -> Option<Patch> {
        let [width, height] = drawing.size();
        let (across, down) = scales(place);
        let size = (pixels(width * across), pixels(height * down));
        let key = (Arc::as_ptr(drawing).addr(), size);
        if !self.drawings.contains_key(&key) {
            let view = upload(shop, size, rasterised(drawing, size)?.data());
            if self.drawings.len() >= MOST_KEPT {
                self.drawings.clear();
            }
            self.drawings.insert(key, (Arc::clone(drawing), view));
        }
        let (_, view) = self.drawings.get(&key)?;
        let covers = Rect::new(0.0, 0.0, width, height);
        Some(Patch {
            view: view.clone(),
            place: stretched(size, covers),
            covers,
        })
    }
}

pub(crate) fn rasterised(drawing: &Drawing, size: (u32, u32)) -> Option<Pixmap> {
    let [width, height] = drawing.size();
    let mut pixmap = Pixmap::new(size.0, size.1)?;
    let scale = Transform::from_scale(
        (f64::from(size.0) / width) as f32,
        (f64::from(size.1) / height) as f32,
    );
    resvg::render(drawing.tree(), scale, &mut pixmap.as_mut());
    Some(pixmap)
}

/// How a picture sits in its box.
pub(super) struct Sitting {
    pub rect: Rect,
    pub fit: Fit,
    /// The point of the picture that stays in sight when it is cut.
    pub focus: [f64; 2],
}

/// A picture scaled to the size it is seen at, cut to its box. `place` leads from the box's pixels to
/// the canvas texture.
pub(super) fn fitted(
    shop: &mut Workshop,
    picture: &Footage,
    sitting: &Sitting,
    place: Affine,
) -> Option<Patch> {
    let rect = sitting.rect;
    let whole = fitted_rect(picture.shown(), sitting);
    let covers = whole.intersect(rect);
    if covers.is_zero_area() {
        return None;
    }
    let (across, down) = scales(place);
    let size = (
        pixels(covers.width() * across),
        pixels(covers.height() * down),
    );
    let place = stretched(size, covers);
    let sheet = shop.lend(size);
    let everything = Rect::new(0.0, 0.0, size.0.into(), size.1.into());
    footage::draw(
        shop,
        picture,
        &footage::Place {
            to: &sheet.view,
            area: [0, 0, size.0, size.1],
            corner: (0.0, 0.0),
            before: Before::EMPTY,
            content: place.inverse().transform_rect_bbox(whole),
            cover: Cover::of(everything, 1.0),
        },
    );
    Some(Patch {
        view: sheet.view,
        place,
        covers,
    })
}

fn fitted_rect((width, height): (u32, u32), sitting: &Sitting) -> Rect {
    let rect = sitting.rect;
    let (width, height) = (f64::from(width), f64::from(height));
    let (across, down) = (rect.width() / width, rect.height() / height);
    let scale = match sitting.fit {
        Fit::Fill => return rect,
        Fit::Cover => across.max(down),
        Fit::Contain => across.min(down),
    };
    let size = Size::new(width * scale, height * scale);
    let free = rect.size() - size;
    let corner = rect.origin()
        + Vec2::new(
            free.width * sitting.focus[0],
            free.height * sitting.focus[1],
        );
    Rect::from_origin_size(corner, size)
}

/// From the pixels of a texture to the rectangle it covers.
fn stretched((width, height): (u32, u32), covers: Rect) -> Affine {
    let across = covers.width() / f64::from(width);
    let down = covers.height() / f64::from(height);
    Affine::translate(covers.origin().to_vec2()) * Affine::scale_non_uniform(across, down)
}

fn pixels(length: f64) -> u32 {
    length.round().clamp(1.0, LONGEST) as u32
}

/// How much longer a step to the right and one down get.
fn scales(place: Affine) -> (f64, f64) {
    let [a, b, c, d, _, _] = place.as_coeffs();
    if scale_of(place) == 0.0 {
        return (0.0, 0.0);
    }
    (Vec2::new(a, b).hypot(), Vec2::new(c, d).hypot())
}

fn upload(shop: &Workshop, size: (u32, u32), rgba: &[u8]) -> TextureView {
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let sheet = Sheet::new(&shop.gpu.device, size, TextureFormat::Rgba8Unorm, usage);
    shop.gpu.queue.write_texture(
        sheet.texture.as_image_copy(),
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.0 * 4),
            rows_per_image: None,
        },
        extent(size),
    );
    sheet.view
}
