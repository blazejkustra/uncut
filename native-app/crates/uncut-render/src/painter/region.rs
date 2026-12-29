use uncut_scene::kurbo::{Affine, Rect};

use crate::textures::{Sheet, stepped};
use crate::workshop::Workshop;

/// A texture that stands for a part of the canvas.
#[derive(Clone, Debug)]
pub(crate) struct Region {
    pub sheet: Sheet,
    /// The canvas pixel of its first pixel.
    pub corner: (f64, f64),
}

impl Region {
    pub fn area(&self) -> Rect {
        let (x, y) = self.corner;
        let (width, height) = self.sheet.size;
        Rect::new(x, y, x + f64::from(width), y + f64::from(height))
    }

    pub fn to_canvas(&self) -> Affine {
        Affine::translate(self.corner)
    }
}

/// The part of `most` that `wanted` needs, in whole pixels, or a bit more.
pub(crate) fn region(shop: &mut Workshop, wanted: Rect, most: Rect) -> Option<Region> {
    let seen = wanted.inflate(1.0, 1.0).intersect(most);
    if seen.width() <= 0.0 || seen.height() <= 0.0 {
        return None;
    }
    let (x, y) = (seen.x0.floor(), seen.y0.floor());
    let length = |to: f64, from: f64, most: f64| {
        let most = (most - from).ceil() as u32;
        stepped((to - from).ceil() as u32).min(most.max(1))
    };
    let size = (length(seen.x1, x, most.x1), length(seen.y1, y, most.y1));
    Some(Region {
        sheet: shop.lend(size),
        corner: (x, y),
    })
}
