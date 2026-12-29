use uncut_model::{Frame, Keyframe};

use crate::clip_box::Size;
use crate::keys::{KeyProperty, value_at};
use crate::params::Params;

const FURTHEST: f64 = 10_000.0;

/// The part of a clip's box that shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipMask {
    pub shape: MaskShape,
    /// Everything but the shape shows.
    pub invert: bool,
    /// From the top left corner of the box.
    pub x: f64,
    pub y: f64,
    /// 0 for the width of the box.
    pub w: f64,
    /// 0 for the height of the box.
    pub h: f64,
    pub radius: f64,
    pub feather: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaskShape {
    Rectangle,
    Ellipse,
}

impl MaskShape {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "rectangle" => Some(Self::Rectangle),
            "ellipse" => Some(Self::Ellipse),
            _ => None,
        }
    }
}

impl ClipMask {
    pub(super) fn new(params: Params) -> Self {
        let place = |key| params.number(key, -FURTHEST..=FURTHEST, 0.0);
        let length = |key| params.number(key, 0.0..=FURTHEST, 0.0);
        let shape = params.text("shape").and_then(MaskShape::parse);
        Self {
            shape: shape.unwrap_or(MaskShape::Rectangle),
            invert: params.get("invert").and_then(|invert| invert.as_bool()) == Some(true),
            x: place("x"),
            y: place("y"),
            w: length("w"),
            h: length("h"),
            radius: params.number("radius", 0.0..=5000.0, 0.0),
            feather: params.number("feather", 0.0..=500.0, 0.0),
        }
    }

    /// The mask with its keys at a frame of the clip, and with the size it has in this box.
    pub fn at(&self, keys: Option<&[Keyframe]>, local: Frame, area: Size, fps: f64) -> Self {
        let keyed = |property, own| value_at(keys, property, local, fps).unwrap_or(own);
        let length = |own: f64, whole: f64| if own > 0.0 { own } else { whole }.max(1.0);
        Self {
            x: keyed(KeyProperty::MaskX, self.x),
            y: keyed(KeyProperty::MaskY, self.y),
            w: length(keyed(KeyProperty::MaskW, self.w), area.width),
            h: length(keyed(KeyProperty::MaskH, self.h), area.height),
            ..*self
        }
    }
    /// The mask of a box that is so many times larger.
    pub fn grown(&self, by: f64) -> Self {
        Self {
            x: self.x * by,
            y: self.y * by,
            w: self.w * by,
            h: self.h * by,
            radius: self.radius * by,
            feather: self.feather * by,
            ..*self
        }
    }
}
