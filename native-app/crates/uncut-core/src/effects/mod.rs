//! What the effects of a clip draw, as numbers. Lengths are canvas pixels.

mod colour;
mod cube;
mod looks;
mod mask;
mod motion;

pub use colour::{Adjust, ClipColour, ColourTable};
pub use cube::{CubeError, MAX_PROJECT_LUTS, read_cube};
pub use looks::{BUILT_IN_LOOKS, BuiltInLook, Look};
pub use mask::{ClipMask, MaskShape};
pub use motion::{Pulse, Shake};

use std::sync::Arc;

use uncut_compat::number::round;
use uncut_model::{Item, ItemType, Media, MediaKind, ModuleUse, Project};

use crate::clip_box::{ClipBox, Size, fitted};
use crate::params::Params;
use crate::source::media_of;
use looks::look_of;

const LOOK: &str = "effect.look";
const ADJUST: &str = "effect.color";
const MASK: &str = "effect.mask";
const ZOOM_PULSE: &str = "effect.zoom-pulse";
/// A sharpen's weight goes in sixteenths.
const SHARPEN_STEPS: f64 = 16.0;
const MOST_FACES: usize = 64;

/// The effects of a clip. They apply in a fixed order, whatever order the item lists them in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipEffects {
    /// Its look, its adjustment and invert, in one table.
    pub colour: Option<Arc<ColourTable>>,
    pub posterize: Option<f64>,
    pub mirror: bool,
    pub shake: Option<Shake>,
    pub pixelate: Option<f64>,
    pub rgb_split: Option<f64>,
    /// The weight of the neighbours, a multiple of 1/16.
    pub sharpen: Option<f64>,
    pub glow: Option<Glow>,
    pub blur: Option<f64>,
    pub pulse: Option<Pulse>,
    pub vignette: Option<Vignette>,
    /// How strong the film grain is.
    pub grain: Option<f64>,
    /// Width over height of what the bars leave.
    pub letterbox: Option<f64>,
    pub key: Option<ChromaKey>,
    pub mask: Option<ClipMask>,
    pub blend: BlendMode,
    pub cutout: Option<Cutout>,
    pub face_blur: Option<FaceBlur>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub amount: f64,
    pub threshold: f64,
    pub radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vignette {
    pub amount: f64,
    pub size: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromaKey {
    /// Encoded sRGB, 0 to 1.
    pub colour: [f32; 3],
    pub tolerance: f64,
    pub softness: f64,
    pub spill: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    #[default]
    Normal,
    Screen,
    Multiply,
    Overlay,
    Add,
    Lighten,
    Darken,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cutout {
    /// Keeps people, else the subject of the picture.
    pub person: bool,
    pub softness: f64,
    pub shrink: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceBlur {
    pub amount: f64,
    pub shape: MaskShape,
    pub feather: f64,
    pub padding: f64,
    /// Only these faces. Empty for every face.
    pub faces: Vec<u32>,
}

/// What the effects of a clip draw. None when they draw nothing. A colour table takes milliseconds
/// to make: keep the answer while the item and the project's tables stay the same.
pub fn clip_effects(item: &Item, project: &Project) -> Option<ClipEffects> {
    if media_of(project, item).is_some_and(|media| !takes_effects(media)) {
        return None;
    }
    let mut effects = ClipEffects::default();
    let mut colour = ClipColour::default();
    for entry in live_effects(item) {
        let params = Params::new(entry.params.as_ref());
        match entry.module.as_str() {
            LOOK => {
                let intensity = params.number("intensity", 0.0..=1.0, 1.0);
                if let Some(look) = look_of(params, project).filter(|_| intensity > 0.0) {
                    colour.look = Some((look, intensity));
                }
            }
            ADJUST => {
                let adjust = Adjust::new(params);
                if adjust != Adjust::default() {
                    colour.adjust = Some(adjust);
                }
            }
            "effect.invert" => colour.invert = true,
            module => effects.add(module, params),
        }
    }
    if colour != ClipColour::default() {
        effects.colour = Some(Arc::new(colour.table()));
    }
    (effects != ClipEffects::default()).then_some(effects)
}

fn live_effects(item: &Item) -> impl Iterator<Item = &ModuleUse> {
    let entries = item.effects.iter().flatten();
    entries.filter(|entry| item.item_type == ItemType::Clip && entry.bypass != Some(true))
}

impl ClipEffects {
    /// Of two entries of one effect the later one counts.
    fn add(&mut self, module: &str, params: Params) {
        match module {
            "effect.blur" => self.blur = Some(params.number("amount", 1.0..=60.0, 8.0)),
            "effect.sharpen" => {
                let weight = params.number("amount", 0.1..=2.0, 0.6);
                let steps = round(weight * SHARPEN_STEPS).max(1.0);
                self.sharpen = Some(steps / SHARPEN_STEPS);
            }
            "effect.vignette" => {
                let amount = params.number("amount", 0.0..=1.0, 0.5);
                if amount > 0.0 {
                    let size = params.number("size", 0.0..=1.0, 0.5);
                    self.vignette = Some(Vignette { amount, size });
                }
            }
            "effect.grain" => {
                let amount = params.number("amount", 0.0..=1.0, 0.35);
                if amount > 0.0 {
                    self.grain = Some(amount);
                }
            }
            "effect.glow" => {
                let amount = params.number("amount", 0.0..=1.0, 0.5);
                if amount > 0.0 {
                    self.glow = Some(Glow {
                        amount,
                        threshold: params.number("threshold", 0.0..=0.95, 0.65),
                        radius: params.number("radius", 2.0..=60.0, 16.0),
                    });
                }
            }
            "effect.rgb-split" => {
                self.rgb_split = Some(round(params.number("amount", 1.0..=40.0, 6.0)));
            }
            "effect.pixelate" => {
                self.pixelate = Some(round(params.number("size", 2.0..=80.0, 16.0)));
            }
            "effect.mirror" => self.mirror = true,
            "effect.posterize" => {
                self.posterize = Some(round(params.number("levels", 2.0..=16.0, 5.0)));
            }
            "effect.shake" => self.shake = Some(Shake::new(params)),
            ZOOM_PULSE => self.pulse = Some(Pulse::new(params)),
            "effect.letterbox" => {
                self.letterbox = Some(params.number("ratio", 1.6..=3.0, 2.39));
            }
            "effect.chroma-key" => {
                self.key = Some(ChromaKey {
                    colour: params.colour("color").unwrap_or([0.0, 1.0, 0.0]),
                    tolerance: params.number("tolerance", 0.0..=1.0, 0.25),
                    softness: params.number("softness", 0.01..=1.0, 0.1),
                    spill: params.number("spill", 0.0..=1.0, 0.5),
                });
            }
            "effect.blend" => {
                let mode = BlendMode::of(params.text("mode").unwrap_or_default());
                if mode != BlendMode::Normal {
                    self.blend = mode;
                }
            }
            MASK => self.mask = Some(ClipMask::new(params)),
            "effect.cutout" => {
                self.cutout = Some(Cutout {
                    person: params.text("mode") != Some("subject"),
                    softness: params.number("softness", 0.05..=1.0, 1.0),
                    shrink: params.number("shrink", 0.0..=1.0, 0.0),
                });
            }
            "effect.face-blur" => {
                self.face_blur = Some(FaceBlur {
                    amount: params.number("amount", 2.0..=80.0, 24.0),
                    shape: params
                        .text("shape")
                        .and_then(MaskShape::parse)
                        .unwrap_or(MaskShape::Ellipse),
                    feather: params.number("feather", 0.0..=100.0, 12.0),
                    padding: params.number("padding", 0.0..=1.0, 0.25),
                    faces: params.whole_numbers("faces", MOST_FACES),
                });
            }
            _ => {}
        }
    }
}

impl BlendMode {
    /// The mode of a blend effect. One without a known mode is a screen.
    fn of(mode: &str) -> Self {
        match mode {
            "normal" => Self::Normal,
            "multiply" => Self::Multiply,
            "overlay" => Self::Overlay,
            "add" => Self::Add,
            "lighten" => Self::Lighten,
            "darken" => Self::Darken,
            _ => Self::Screen,
        }
    }
}

/// Patterns of film grain that take turns, and for how many frames each stays.
pub const GRAIN_PATTERNS: usize = 6;
const GRAIN_HOLD: f64 = 2.0;

/// The pattern that grain shows at a frame of a clip.
pub fn grain_pattern(local: f64) -> usize {
    (local.max(0.0) / GRAIN_HOLD) as usize % GRAIN_PATTERNS
}

/// What time changes about effects whose settings stay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectMoment {
    grain: Option<usize>,
    shake: Option<(f64, f64)>,
}

impl ClipEffects {
    /// Effects that stay the same draw the same at moments that are the same.
    pub fn moment(&self, local: f64, seconds: f64) -> EffectMoment {
        EffectMoment {
            grain: self.grain.map(|_| grain_pattern(local)),
            shake: self.shake.map(|shake| shake.offset_at(seconds)),
        }
    }
}

/// Whether effects are drawn on a media. Drawings (SVG) go without.
pub fn takes_effects(media: &Media) -> bool {
    let is_drawing = media.path.to_ascii_lowercase().ends_with(".svg");
    media.kind != MediaKind::Image || !is_drawing
}

/// The mask alone, without the work the other effects take.
pub fn mask_of(item: &Item) -> Option<ClipMask> {
    let mask = live_effects(item)
        .filter(|entry| entry.module == MASK)
        .last()?;
    Some(ClipMask::new(Params::new(mask.params.as_ref())))
}

/// The pulse alone, without the work the other effects take.
pub fn pulse_of(item: &Item) -> Option<Pulse> {
    let pulse = live_effects(item)
        .filter(|entry| entry.module == ZOOM_PULSE)
        .last()?;
    Some(Pulse::new(Params::new(pulse.params.as_ref())))
}

/// The whole pixels the effects work on: the picture as it fits its box, before any zoom.
pub fn picture_size(clip_box: &ClipBox, picture: Option<Size>) -> Size {
    let fitted = fitted(clip_box.area, clip_box.fit, picture);
    Size {
        width: round(fitted.w).max(1.0),
        height: round(fitted.h).max(1.0),
    }
}
