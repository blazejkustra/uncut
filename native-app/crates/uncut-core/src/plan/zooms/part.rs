//! A part of the picture, and where a clip goes to show that part as large as the canvas.

use uncut_model::{Canvas, Item, Keyframe, Media, Transform};

use crate::clip_box::{ClipBox, Rect, Size, resting_area};
use crate::effects::{MaskShape, mask_of};
use crate::keys::{KeyProperty, value_at};
use crate::plan::item_box::kept_part;
use crate::scaling::can_scale_box;

/// The smallest part is this share of the canvas, and the largest one.
const SMALLEST: f64 = 1.0 / 8.0;
const LARGEST: f64 = 0.96;
/// The share of a round corner's radius that a square corner has to stay away from the edge.
const ROUND: f64 = 1.0 - std::f64::consts::FRAC_1_SQRT_2;

/// The values of the keys that place a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

impl View {
    /// Nobody sees a difference between these.
    pub(super) fn is_like(&self, other: &Self) -> bool {
        let is_near = |one: f64, other: f64| (one - other).abs() < 0.5;
        is_near(self.x, other.x)
            && is_near(self.y, other.y)
            && (self.scale - other.scale).abs() < 0.002
    }
}

/// How a clip lies in the canvas before it zooms.
pub(super) struct Lying {
    canvas: Size,
    /// The box at scale 1, and its scale.
    own: Rect,
    scale: f64,
    /// What shows of the clip, from the middle of its box, as the box is turned.
    seen: Rect,
    /// In radians.
    turn: f64,
}

/// The transform of a clip whose box may grow with it.
pub(super) fn growing(
    item: &Item,
    media: Option<&Media>,
    canvas: &Canvas,
) -> Result<Transform, String> {
    let picture = media.and_then(Size::of_media);
    if !can_scale_box(item, canvas, picture) {
        return Err(
            "This clip is scaled inside a smaller box. Set its Scale to 100% first, then zoom."
                .into(),
        );
    }
    Ok(Transform {
        scale_box: Some(true),
        ..item.transform.clone().unwrap_or_else(Transform::new)
    })
}

/// Where the clip is at a frame with these keys.
pub(super) fn view_at(
    transform: &Transform,
    keys: &[Keyframe],
    picture: Option<Size>,
    canvas: &Canvas,
    local: f64,
) -> View {
    let area = resting_area(transform, canvas, picture);
    let keyed = |property| value_at(Some(keys), property, local, canvas.fps);
    let scale = transform.scale.filter(|scale| *scale > 0.0).unwrap_or(1.0);
    View {
        x: keyed(KeyProperty::X).unwrap_or(area.x),
        y: keyed(KeyProperty::Y).unwrap_or(area.y),
        scale: keyed(KeyProperty::Scale).unwrap_or(scale),
    }
}

impl Lying {
    pub(super) fn new(
        item: &Item,
        media: Option<&Media>,
        canvas: &Canvas,
        (view, local): (View, f64),
    ) -> Result<Self, String> {
        let transform = Transform {
            x: Some(view.x),
            y: Some(view.y),
            scale: Some(view.scale),
            ..growing(item, media, canvas)?
        };
        let picture = media.and_then(Size::of_media);
        let shown = ClipBox::at(&transform, None, canvas, picture, local);
        let turn = transform.rotate.unwrap_or(0.0).to_radians();
        Ok(Self {
            canvas: Size::of_canvas(canvas),
            own: shown.own(),
            scale: shown.scale,
            seen: seen_of(item, &shown, local, canvas.fps),
            turn,
        })
    }

    /// The part with the shape of the canvas that is nearest to a drawn one, all of it picture.
    pub(super) fn nearest(&self, drawn: &Rect) -> Rect {
        let (width, height) = (self.canvas.width, self.canvas.height);
        let shape = height / width;
        let (sin, cos) = (self.turn.sin().abs(), self.turn.cos().abs());
        let turned = (cos + shape * sin, sin + shape * cos);
        let room = f64::min(self.seen.w / turned.0, self.seen.h / turned.1);
        let asked = f64::max(drawn.w, drawn.h / shape);
        let most = room.min(width);
        let w = asked.max(width * SMALLEST).min(most);
        let (half_across, half_down) = (w * turned.0 / 2.0, w * turned.1 / 2.0);

        let middle = self.own.middle();
        let at = drawn.middle();
        let (x, y) = turn((at.0 - middle.0, at.1 - middle.1), -self.turn);
        let inside = |at: f64, start: f64, length: f64, half: f64| {
            let (least, most) = (start + half, start + length - half);
            if least >= most {
                f64::midpoint(least, most)
            } else {
                at.clamp(least, most)
            }
        };
        let x = inside(x, self.seen.x, self.seen.w, half_across);
        let y = inside(y, self.seen.y, self.seen.h, half_down);
        let (x, y) = turn((x, y), self.turn);
        Rect {
            x: middle.0 + x - w / 2.0,
            y: middle.1 + y - w * shape / 2.0,
            w,
            h: w * shape,
        }
    }

    pub(super) fn is_all(&self, part: &Rect) -> bool {
        part.w >= self.canvas.width * LARGEST
    }

    /// Where the clip goes to show a part as large as the canvas.
    pub(super) fn view_of(&self, part: &Rect) -> View {
        let scale = up(self.scale * self.canvas.width / part.w);
        let growth = scale / self.scale;
        let part = self.nearest(&Rect {
            w: self.canvas.width / growth,
            h: self.canvas.height / growth,
            x: part.middle().0 - self.canvas.width / growth / 2.0,
            y: part.middle().1 - self.canvas.height / growth / 2.0,
        });
        let (own, aim) = (self.own.middle(), part.middle());
        let middle = (
            self.canvas.width / 2.0 + (own.0 - aim.0) * growth,
            self.canvas.height / 2.0 + (own.1 - aim.1) * growth,
        );
        View {
            x: hundredths(middle.0 - self.own.w / 2.0),
            y: hundredths(middle.1 - self.own.h / 2.0),
            scale,
        }
    }

    /// The part that shows when the clip is there.
    pub(super) fn part_of(&self, view: &View) -> Rect {
        let growth = view.scale / self.scale;
        let own = self.own.middle();
        let middle = (view.x + self.own.w / 2.0, view.y + self.own.h / 2.0);
        let (w, h) = (self.canvas.width / growth, self.canvas.height / growth);
        Rect {
            x: own.0 + (self.canvas.width / 2.0 - middle.0) / growth - w / 2.0,
            y: own.1 + (self.canvas.height / 2.0 - middle.1) / growth - h / 2.0,
            w,
            h,
        }
    }
}

fn seen_of(item: &Item, shown: &ClipBox, local: f64, fps: f64) -> Rect {
    let crop = mask_of(item).filter(|crop| !crop.invert);
    let kept = match &crop {
        Some(_) => kept_part(item, shown, local, fps),
        None => shown.visible_part(),
    };
    let kept = kept.scaled_about((0.0, 0.0), shown.grown);
    let mut inset = (shown.radius * ROUND, shown.radius * ROUND);
    if let Some(crop) = crop.map(|crop| crop.grown(shown.grown)) {
        inset = match crop.shape {
            MaskShape::Ellipse => (kept.w * ROUND / 2.0, kept.h * ROUND / 2.0),
            MaskShape::Rectangle => (
                inset.0.max(crop.radius * ROUND),
                inset.1.max(crop.radius * ROUND),
            ),
        };
        inset = (inset.0 + crop.feather, inset.1 + crop.feather);
    }
    let (across, down) = (inset.0.min(kept.w / 4.0), inset.1.min(kept.h / 4.0));
    Rect {
        x: kept.x - shown.area.w / 2.0 + across,
        y: kept.y - shown.area.h / 2.0 + down,
        w: kept.w - 2.0 * across,
        h: kept.h - 2.0 * down,
    }
}

fn turn((x, y): (f64, f64), by: f64) -> (f64, f64) {
    let (sin, cos) = by.sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

pub(super) fn hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// A scale that a key can keep, never a hair too small.
pub(super) fn up(scale: f64) -> f64 {
    (scale * 10_000.0 - 1e-6).ceil() / 10_000.0
}
