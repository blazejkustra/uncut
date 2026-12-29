use uncut_compat::number::round;
use uncut_model::{Canvas, Object, Theme, Transform};

use super::look::{TextLook, look_of_preset};

/// Where a text is, in canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPlacement {
    pub x: f64,
    pub y: f64,
    /// None for a text as wide as its longest line.
    pub w: Option<f64>,
    /// Of the letters.
    pub size: f64,
}

/// The space to keep free at the canvas's edges.
pub fn safe_margin(canvas: &Canvas, theme: Option<&Theme>) -> f64 {
    let own = theme.and_then(|theme| theme.margin);
    own.unwrap_or_else(|| round(f64::min(canvas.width, canvas.height) / 15.0))
}

/// The look an item's style names.
pub fn look_of(style: Option<&Object>) -> &'static TextLook {
    let preset = style.and_then(|style| style.get("preset"));
    look_of_preset(preset.and_then(|preset| preset.as_str()))
}

impl TextPlacement {
    /// The item's own numbers, else its look's. A look's width needs its own x.
    pub fn new(
        transform: Option<&Transform>,
        style: Option<&Object>,
        canvas: &Canvas,
        theme: Option<&Theme>,
    ) -> Self {
        let look = look_of(style);
        let margin = safe_margin(canvas, theme);
        let own = |read: fn(&Transform) -> Option<f64>| transform.and_then(read);
        let look_x = if look.span {
            margin
        } else {
            canvas.width * look.x
        };
        let look_w = if look.span {
            Some(canvas.width - 2.0 * margin)
        } else {
            look.w.map(|w| canvas.width * w)
        };
        let own_x = own(|transform| transform.x);
        let own_size = style.and_then(|style| style.get("size")?.as_f64());
        Self {
            x: own_x.unwrap_or(look_x),
            y: own(|transform| transform.y).unwrap_or(canvas.height * look.y),
            w: own(|transform| transform.w).or(look_w.filter(|_| own_x.is_none())),
            size: own_size.unwrap_or(canvas.height * look.size),
        }
    }
}
