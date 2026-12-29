//! What the effects of a clip do to its picture, in the pixels of the picture at its own size.

use std::sync::Arc;

use uncut_core::clip_box::Size;
use uncut_core::effects::{ChromaKey, ClipEffects, ColourTable, Shake};
use uncut_scene::BLUR_REACH;
use uncut_scene::kurbo::Rect;

use super::finish::Finish;

const SMALLEST_GLOW: f64 = 0.5;

/// The steps that change the picture itself, in their fixed order. A mask, a blend mode and what lies
/// on the picture come later.
#[derive(Clone, Debug)]
pub(super) struct Recipe {
    pub key: Option<ChromaKey>,
    pub is_mirrored: bool,
    /// Where the picture lies in its own frame, beyond it when it shakes.
    pub place: Rect,
    /// The side of a block, 1 for none.
    pub block: f64,
    pub table: Option<Arc<ColourTable>>,
    pub levels: Option<f64>,
    pub split: f64,
    pub sharpen: f64,
    pub glow: Option<GlowStep>,
    /// The sigma of a blur, 0 for none.
    pub blur: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GlowStep {
    pub amount: f64,
    pub threshold: f64,
    pub sigma: f64,
}

impl PartialEq for Recipe {
    fn eq(&self, other: &Self) -> bool {
        let has_same_table = match (&self.table, &other.table) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        has_same_table
            && self.key == other.key
            && self.is_mirrored == other.is_mirrored
            && self.place == other.place
            && self.block == other.block
            && self.levels == other.levels
            && self.split == other.split
            && self.sharpen == other.sharpen
            && self.glow == other.glow
            && self.blur == other.blur
    }
}

impl Recipe {
    /// `size` is the picture's own, `scale` its pixels per canvas pixel.
    pub fn of(effects: &ClipEffects, size: Size, scale: f64, seconds: f64) -> Self {
        let whole_pixels = |length: Option<f64>| (length.unwrap_or(0.0) * scale).round();
        let glow = effects.glow.map(|glow| GlowStep {
            amount: glow.amount,
            threshold: glow.threshold,
            sigma: (glow.radius * scale).max(SMALLEST_GLOW),
        });
        let shaken = effects
            .shake
            .map(|shake| shaken(&shake, size, scale, seconds));
        Self {
            key: effects.key,
            is_mirrored: effects.mirror,
            place: shaken.unwrap_or(Rect::new(0.0, 0.0, size.width, size.height)),
            block: whole_pixels(effects.pixelate).max(1.0),
            table: effects.colour.clone(),
            levels: effects.posterize,
            split: whole_pixels(effects.rgb_split),
            sharpen: effects.sharpen.unwrap_or(0.0),
            glow,
            blur: effects.blur.unwrap_or(0.0) * scale,
        }
    }

    /// Whether one of the steps works on single pixels or on a number of them, so that it looks
    /// different on a smaller picture.
    pub fn counts_pixels(effects: &ClipEffects) -> bool {
        effects.pixelate.is_some()
            || effects.rgb_split.is_some()
            || effects.sharpen.is_some()
            || effects.posterize.is_some()
            || effects.shake.is_some()
    }

    /// Whether a pixel of the result depends on more than its own place.
    pub fn looks_around(&self) -> bool {
        self.block > 1.0
            || self.split > 0.0
            || self.sharpen > 0.0
            || self.glow.is_some()
            || self.blur > 0.0
    }

    pub fn keyed(&self, finish: Finish) -> Finish {
        self.key.as_ref().map_or(finish, |key| finish.keyed(key))
    }

    pub fn graded(&self, finish: Finish) -> Finish {
        finish.graded(self.table.is_some(), self.levels)
    }

    /// How far around a pixel the picture is read, but for the blur.
    pub fn reach(&self) -> f64 {
        let glow = self.glow.map_or(0.0, |glow| BLUR_REACH * glow.sigma + 2.0);
        glow + self.split + 1.0
    }
}

/// Drawn a little larger, by whole pixels, so that its edges never show.
fn shaken(shake: &Shake, size: Size, scale: f64, seconds: f64) -> Rect {
    let in_pixels = Shake {
        amount: shake.amount * scale,
        ..*shake
    };
    let zoom = in_pixels.zoom(size);
    let zoomed = Size {
        width: (size.width * zoom).round().max(size.width),
        height: (size.height * zoom).round().max(size.height),
    };
    let (x, y) = shake.window_at(seconds, size, zoomed, scale);
    Rect::new(-x, -y, zoomed.width - x, zoomed.height - y)
}
