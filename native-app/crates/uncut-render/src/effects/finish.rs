//! What happens to a clip's picture in the same draw that lays it down.

use bytemuck::{Pod, Zeroable};
use uncut_core::effects::{ChromaKey, ClipEffects, ClipMask, MaskShape};
use uncut_scene::kurbo::Rect;

const KEYS: u32 = 1;
const GRADES: u32 = 2;
const CLAMPS: u32 = 4;
const NO_CHANNEL: u32 = 3;
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];
/// How far grain moves a colour at the most, as a deviation.
const GRAIN: f64 = 0.11;
/// How opaque the corners of a vignette are at the most.
const VIGNETTE: f64 = 0.9;
const USUAL_SIDE: f64 = 1080.0;

/// The same as `Finish` in `finish.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct Finish {
    key: [f32; 4],
    mask: [f32; 4],
    dressed: [f32; 4],
    spill: f32,
    spill_channel: u32,
    levels: f32,
    steps: u32,
    mask_shape: u32,
    mask_inverts: u32,
    mask_radius: f32,
    mask_feather: f32,
    vignette: [f32; 2],
    grain: f32,
    grain_seed: u32,
    bars: [f32; 2],
    below: [f32; 2],
    blend: u32,
    output: u32,
    grain_unit: f32,
    rest: u32,
}

/// What a draw leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Output {
    /// Colours and alpha apart, for a step that looks around.
    Apart = 1,
    /// Premultiplied, for a step that mixes pixels.
    Joined = 2,
}

/// Mixes that need a copy of what lies beneath, as `mixed_with` in `finish.wgsl` counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mix {
    Overlay = 1,
    Add = 2,
    Lighten = 3,
    Darken = 4,
}

impl Finish {
    /// Changes nothing.
    pub fn plain() -> Self {
        Self {
            spill_channel: NO_CHANNEL,
            bars: [f32::MIN, f32::MAX],
            ..Self::zeroed()
        }
    }

    pub fn is_plain(&self) -> bool {
        *self == Self::plain()
    }

    pub fn to(self, output: Output) -> Self {
        Self {
            output: output as u32,
            steps: self.steps | CLAMPS,
            ..self
        }
    }

    pub fn keyed(self, key: &ChromaKey) -> Self {
        let colour = key.colour.map(f64::from);
        let (cb, cr) = chroma_of(colour);
        Self {
            key: [cb, cr, key.tolerance, key.softness].map(|value| value as f32),
            spill: key.spill as f32,
            spill_channel: spill_channel(colour),
            steps: self.steps | KEYS,
            ..self
        }
    }

    /// Looks the colours up in the table that is bound, and leaves only so many levels of them.
    pub fn graded(self, has_table: bool, levels: Option<f64>) -> Self {
        let step = |is_there: bool, step| if is_there { step } else { 0 };
        let steps = step(has_table, GRADES) | step(levels.is_some(), CLAMPS);
        Self {
            levels: levels.unwrap_or(0.0) as f32,
            steps: self.steps | steps,
            ..self
        }
    }

    /// `frame` is the clip's box in pixels, `scale` leads to them from canvas pixels.
    pub fn masked(self, mask: &ClipMask, frame: Rect, (across, down): (f64, f64)) -> Self {
        let length = |own: f64, scale: f64, whole: f64| if own > 0.0 { own * scale } else { whole };
        let half_width = length(mask.w, across, frame.width()) / 2.0;
        let half_height = length(mask.h, down, frame.height()) / 2.0;
        let middle = (
            frame.x0 + mask.x * across + half_width,
            frame.y0 + mask.y * down + half_height,
        );
        let scale = across.min(down);
        Self {
            mask: [middle.0, middle.1, half_width, half_height].map(|value| value as f32),
            mask_shape: match mask.shape {
                MaskShape::Rectangle => 1,
                MaskShape::Ellipse => 2,
            },
            mask_inverts: u32::from(mask.invert),
            mask_radius: (mask.radius * scale) as f32,
            mask_feather: (mask.feather * scale) as f32,
            ..self
        }
    }

    /// A vignette and bars on the part of the picture that is seen.
    pub fn dressed(self, effects: &ClipEffects, seen: Rect, (across, down): (f64, f64)) -> Self {
        let mut dressed = Self {
            dressed: corners(seen),
            ..self
        };
        if let Some(vignette) = effects.vignette {
            let (inner, dark) = (0.15 + 0.6 * vignette.size, VIGNETTE * vignette.amount);
            dressed.vignette = [inner as f32, dark as f32];
        }
        let left = effects
            .letterbox
            .map_or(f64::INFINITY, |ratio| seen.width() / across / ratio * down);
        let bar = (seen.height() - left) / 2.0;
        if bar > 0.0 {
            dressed.bars = [seen.y0 + bar, seen.y1 - bar].map(|edge| edge.round() as f32);
        }
        dressed
    }

    /// Grain on the part of the picture that is seen, for a frame of the clip on a canvas texture of
    /// this size.
    pub fn grained(self, amount: f64, frame: u32, seen: Rect, (width, height): (u32, u32)) -> Self {
        Self {
            dressed: corners(seen),
            grain: (GRAIN * amount) as f32,
            grain_seed: frame,
            grain_unit: (f64::from(width.min(height)) / USUAL_SIDE) as f32,
            ..self
        }
    }

    pub fn mixed(self, mix: Mix, below: (f64, f64)) -> Self {
        Self {
            blend: mix as u32,
            below: [below.0 as f32, below.1 as f32],
            ..self.clamped()
        }
    }

    /// Keeps the colours between black and white.
    pub fn clamped(self) -> Self {
        Self {
            steps: self.steps | CLAMPS,
            ..self
        }
    }
}

fn corners(rect: Rect) -> [f32; 4] {
    [rect.x0, rect.y0, rect.x1, rect.y1].map(|value| value as f32)
}

/// Whether anything lies on the picture.
pub(crate) fn is_dressed(effects: &ClipEffects) -> bool {
    effects.vignette.is_some() || effects.letterbox.is_some()
}

fn chroma_of([red, green, blue]: [f64; 3]) -> (f64, f64) {
    let luma = LUMA[0] * red + LUMA[1] * green + LUMA[2] * blue;
    (
        (blue - luma) / (2.0 * (1.0 - LUMA[2])),
        (red - luma) / (2.0 * (1.0 - LUMA[0])),
    )
}

/// Green or blue, when that is what the key's colour is.
fn spill_channel([red, green, blue]: [f64; 3]) -> u32 {
    if green > red && green >= blue {
        1
    } else if blue > red && blue > green {
        2
    } else {
        NO_CHANNEL
    }
}
