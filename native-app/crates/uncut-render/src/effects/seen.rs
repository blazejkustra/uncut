//! What was seen in the footage: faces are blurred and a background goes before anything else is
//! done to the picture.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use uncut_core::clip_box;
use uncut_core::effects::{Cutout, FaceBlur, MaskShape};
use uncut_media::Matte;
use uncut_scene::kurbo::Rect;
use wgpu::{TextureFormat, TextureUsages, TextureView};

use crate::Layer;
use crate::cover::Cover;
use crate::footage::{self, Footage};
use crate::ground::whole;
use crate::passes::{Before, Blend, Draw, Program};
use crate::textures::{Sheet, WORKING, extent};
use crate::workshop::Workshop;

const MOST_FACES: usize = 32;
/// Where a matte is cut with no shrink, and with all of it. Vision's lie a little outside of the
/// person, where the old background still shows.
const CUT: f64 = 0.62;
const SHRUNK: f64 = 0.95;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Values {
    /// Left, top, width and height in pixels of the picture.
    faces: [[f32; 4]; MOST_FACES],
    count: u32,
    is_round: u32,
    feather: f32,
    has_matte: u32,
    cut: f32,
    softness: f32,
    /// How far a pixel of the edge looks for a colour of its own.
    reach: f32,
    rest: f32,
}

/// All of it that a kept picture depends on.
#[derive(Clone, Debug, Default)]
pub(super) struct SeenNow {
    faces: Vec<clip_box::Rect>,
    blur: Option<FaceBlur>,
    matte: Option<(Arc<Matte>, Cutout)>,
}

impl PartialEq for SeenNow {
    fn eq(&self, other: &Self) -> bool {
        let has_same_matte = match (&self.matte, &other.matte) {
            (None, None) => true,
            (Some((one, cutout)), Some((other, theirs))) => {
                Arc::ptr_eq(one, other) && cutout == theirs
            }
            _ => false,
        };
        has_same_matte && self.faces == other.faces && self.blur == other.blur
    }
}

impl SeenNow {
    pub fn of(layer: &Layer) -> Self {
        let Some(effects) = &layer.effects else {
            return Self::default();
        };
        let blur = effects.face_blur.clone();
        let blur = blur.filter(|_| !layer.faces.is_empty());
        Self {
            faces: blur.iter().flat_map(|_| layer.faces.clone()).collect(),
            blur,
            matte: layer.matte.clone().zip(effects.cutout),
        }
    }

    fn is_nothing(&self) -> bool {
        self.blur.is_none() && self.matte.is_none()
    }
}

/// The footage with its faces blurred and without its background. `scale` is in pixels per canvas
/// pixel. None when it stays as it is.
pub(crate) fn seen_in(
    shop: &mut Workshop,
    footage: &Footage,
    layer: &Layer,
    content: Rect,
    scale: f64,
) -> Option<Footage> {
    let now = SeenNow::of(layer);
    if now.is_nothing() || content.is_zero_area() {
        return None;
    }
    let (width, height) = footage.shown();
    let smaller = (content.width() / f64::from(width)).min(1.0);
    let size = [width, height].map(|side| (f64::from(side) * smaller).round().max(1.0));
    let plain = shop.lend((size[0] as u32, size[1] as u32));
    let own = Rect::new(0.0, 0.0, size[0], size[1]);
    let place = footage::Place {
        to: &plain.view,
        area: whole(&plain),
        corner: (0.0, 0.0),
        before: Before::EMPTY,
        content: own,
        cover: Cover::of(own, 1.0),
    };
    footage::draw(shop, footage, &place);

    let per_canvas = scale * size[0] / content.width();
    let mut values = Values {
        reach: (size[0].max(size[1]) / 1920.0).max(0.5) as f32,
        ..Values::zeroed()
    };
    let mut blurred = plain.clone();
    if let Some(blur) = &now.blur {
        blurred = shop.blurred(&plain, (blur.amount * per_canvas).max(0.5));
        values.is_round = u32::from(blur.shape == MaskShape::Ellipse);
        values.feather = (blur.feather * per_canvas).max(1.0) as f32;
        values.count = now.faces.len().min(MOST_FACES) as u32;
        for (to, face) in values.faces.iter_mut().zip(&now.faces) {
            *to = padded(face, blur.padding, size);
        }
    }
    let matte = now.matte.as_ref().map(|(matte, cutout)| {
        values.has_matte = 1;
        let cut = CUT + (SHRUNK - CUT) * cutout.shrink;
        let whole_inside = 2.0 * (1.0 - cut);
        values.cut = cut as f32;
        values.softness = cutout.softness.min(whole_inside) as f32;
        uploaded(shop, matte)
    });
    let to = shop.lend(plain.size);
    let mut pictures = vec![&plain.view, &blurred.view];
    pictures.extend(&matte);
    shop.draw(&Draw {
        program: Program::Seen,
        values: &values,
        pictures: &pictures,
        volume: None,
        to: &to.view,
        format: WORKING,
        area: whole(&to),
        before: Before::EMPTY,
        blend: Blend::Replace,
    });
    Some(Footage::of_sheet(&to))
}

fn padded(face: &clip_box::Rect, padding: f64, [width, height]: [f64; 2]) -> [f32; 4] {
    let (more_across, more_down) = (face.w * padding, face.h * padding);
    [
        (face.x - more_across) * width,
        (face.y - more_down) * height,
        (face.w + 2.0 * more_across) * width,
        (face.h + 2.0 * more_down) * height,
    ]
    .map(|side| side as f32)
}

fn uploaded(shop: &Workshop, matte: &Matte) -> TextureView {
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let sheet = Sheet::new(&shop.gpu.device, matte.size, TextureFormat::R8Unorm, usage);
    shop.gpu.queue.write_texture(
        sheet.texture.as_image_copy(),
        &matte.alpha,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(matte.size.0),
            rows_per_image: None,
        },
        extent(matte.size),
    );
    sheet.view
}
