//! The box a clip or a component is drawn in, in canvas pixels.

use uncut_model::{Canvas, Fit, Frame, Keyframe, Media, Transform};

use crate::keys::{KeyProperty, value_at};
use crate::transition::TransitionEffect;

const SMALLEST_SCALE: f64 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    /// The size of a media's picture, when it is known.
    pub fn of_media(media: &Media) -> Option<Self> {
        let probe = media.probe.as_ref()?;
        let known = |length: Option<f64>| length.filter(|length| *length > 0.0);
        Some(Self {
            width: known(probe.width)?,
            height: known(probe.height)?,
        })
    }

    pub fn of_canvas(canvas: &Canvas) -> Self {
        Self {
            width: canvas.width,
            height: canvas.height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    fn middle(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    fn scaled_about(&self, (x, y): (f64, f64), scale: f64) -> Self {
        Self {
            x: x + (self.x - x) * scale,
            y: y + (self.y - y) * scale,
            w: self.w * scale,
            h: self.h * scale,
        }
    }

    fn moved(&self, x: f64, y: f64) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..*self
        }
    }
}

/// A clip's box at one frame. It cuts off what of the picture lies outside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipBox {
    pub area: Rect,
    pub fit: Fit,
    /// Of the picture, about the middle of the box.
    pub scale: f64,
    pub opacity: f64,
    /// Of the corners, at most half the shorter side.
    pub radius: f64,
    /// Where the whole picture lands, scale applied.
    pub content: Rect,
}

impl ClipBox {
    /// The box at `local` frames from the item's start. `picture` is the size of what it shows.
    pub fn at(
        transform: &Transform,
        keys: Option<&[Keyframe]>,
        canvas: &Canvas,
        picture: Option<Size>,
        local: Frame,
    ) -> Self {
        let keyed = |property| value_at(keys, property, local, canvas.fps);
        let rest = resting_area(transform, canvas, picture);
        let area = Rect {
            x: keyed(KeyProperty::X).unwrap_or(rest.x),
            y: keyed(KeyProperty::Y).unwrap_or(rest.y),
            ..rest
        };
        let own_scale = transform.scale.filter(|scale| *scale > 0.0).unwrap_or(1.0);
        let scale = keyed(KeyProperty::Scale)
            .unwrap_or(own_scale)
            .max(SMALLEST_SCALE);
        let opacity = keyed(KeyProperty::Opacity)
            .or(transform.opacity)
            .unwrap_or(1.0);
        let fit = transform.fit.unwrap_or(Fit::Contain);
        let radius = transform.radius.unwrap_or(0.0).max(0.0);
        Self {
            area,
            fit,
            scale,
            opacity: opacity.clamp(0.0, 1.0),
            radius: radius.min(area.w / 2.0).min(area.h / 2.0),
            content: fitted(area, fit, picture).scaled_about(area.middle(), scale),
        }
    }

    /// The box moved and zoomed by a transition. Its size stays.
    pub fn with_transition(&self, effect: &TransitionEffect) -> Self {
        let (x, y) = (effect.shift_x, effect.shift_y);
        let zoomed = self.zoomed(effect.zoom);
        Self {
            area: self.area.moved(x, y),
            content: zoomed.content.moved(x, y),
            ..zoomed
        }
    }

    /// The box with its picture `zoom` times larger.
    pub fn zoomed(&self, zoom: f64) -> Self {
        if zoom == 1.0 {
            return *self;
        }
        Self {
            scale: self.scale * zoom,
            content: self.content.scaled_about(self.area.middle(), zoom),
            ..*self
        }
    }

    /// The part of the box its picture covers, from the box's corner.
    pub fn visible_part(&self) -> Rect {
        let (area, content) = (self.area, self.content);
        let left = f64::max(area.x, content.x);
        let top = f64::max(area.y, content.y);
        let right = f64::min(area.x + area.w, content.x + content.w);
        let bottom = f64::min(area.y + area.h, content.y + content.h);
        Rect {
            x: left - area.x,
            y: top - area.y,
            w: (right - left).max(0.0),
            h: (bottom - top).max(0.0),
        }
    }
}

/// The box before keys. Without a width and a height it is the whole canvas, with one of them the
/// other follows the picture's shape, and without a position it is in the middle.
pub fn resting_area(transform: &Transform, canvas: &Canvas, picture: Option<Size>) -> Rect {
    let shape = picture.unwrap_or(Size::of_canvas(canvas));
    let aspect = shape.width / shape.height;
    let given = |length: Option<f64>| length.filter(|length| *length > 0.0);
    let (w, h) = match (given(transform.w), given(transform.h)) {
        (None, None) => (canvas.width, canvas.height),
        (None, Some(h)) => (h * aspect, h),
        (Some(w), None) => (w, w / aspect),
        (Some(w), Some(h)) => (w, h),
    };
    Rect {
        x: transform.x.unwrap_or((canvas.width - w) / 2.0),
        y: transform.y.unwrap_or((canvas.height - h) / 2.0),
        w,
        h,
    }
}

/// Where a picture lands in an area at scale 1. A picture of unknown size fills it.
pub fn fitted(area: Rect, fit: Fit, picture: Option<Size>) -> Rect {
    let Some(picture) = picture else { return area };
    let (across, down) = (area.w / picture.width, area.h / picture.height);
    let scale = match fit {
        Fit::Fill => return area,
        Fit::Cover => across.max(down),
        Fit::Contain => across.min(down),
    };
    let (w, h) = (picture.width * scale, picture.height * scale);
    Rect {
        x: area.x + (area.w - w) / 2.0,
        y: area.y + (area.h - h) / 2.0,
        w,
        h,
    }
}
