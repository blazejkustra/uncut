//! Shots that fill the picture fill it in its new shape too, zoomed and centred as they were.

use uncut_model::{Fit, Item, ItemType, JsonField as _, Keyframe, ModuleUse, Object, Transform};

use super::side::Change;
use super::stage::{Clip, Stage};
use crate::clip_box::{Rect, Size, fitted};
use crate::effects::{MASK, MaskShape, mask_of};
use crate::keys::{KeyProperty, value_at};
use crate::plan::item_box::{is_keyed, kept_part, keys_field, keys_of, transform_field};
use crate::plan::zooms::{Zoom, zooms_of};

/// A picture that covers this much of the canvas was meant to fill it: cameras differ a little from
/// the shapes of films.
pub(super) const ALMOST: f64 = 0.9;
/// The edge of a picture that fills the canvas may be this far off.
const NEAR: f64 = 2.0;

/// The cosine of the most a shot of the whole canvas is tilted and still meant to fill it, black
/// corners or not.
const TILTED: f64 = 0.9;

/// A zoom this large looks at a part of the picture, and a smaller one only comes closer.
pub(super) const PART: f64 = 1.35;
/// A zoom comes at least this much closer in the new shape, so that it stays a zoom.
const STILL_A_ZOOM: f64 = 1.025;

type Pair = (f64, f64);

fn hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn turned((x, y): Pair, turn: f64) -> Pair {
    let (sin, cos) = turn.sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

/// The least box turned like the shot that covers the canvas.
fn view_of((width, height): Pair, turn: f64) -> Pair {
    let (sin, cos) = (turn.sin().abs(), turn.cos().abs());
    (width * cos + height * sin, width * sin + height * cos)
}

/// How large a view is in a picture of this size.
fn share_of(view: Pair, size: Pair) -> f64 {
    (view.0 / size.0).max(view.1 / size.1)
}

struct Moment {
    frame: f64,
    middle: Pair,
    scale: f64,
    /// What shows of the clip, and what of it the new box doesn't cut off, from the middle of the box.
    seen: Rect,
    reach: Rect,
    /// How much of the scale stays, so that the part a zoom looks at has room in the new shape.
    loosened: f64,
}

impl Moment {
    /// The middle of the canvas, from the middle of the box, as the box is turned.
    fn aim(&self, (width, height): Pair, turn: f64) -> Pair {
        let away = (width / 2.0 - self.middle.0, height / 2.0 - self.middle.1);
        turned(away, -turn)
    }

    fn is_as_large_as(&self, (w, h): Pair) -> bool {
        self.seen.w >= w - NEAR && self.seen.h >= h - NEAR
    }

    fn covers(&self, aim: Pair, (w, h): Pair) -> bool {
        let is_over = |start: f64, length: f64, at: f64, view: f64| {
            start <= at - view / 2.0 + NEAR && start + length >= at + view / 2.0 - NEAR
        };
        is_over(self.seen.x, self.seen.w, aim.0, w) && is_over(self.seen.y, self.seen.h, aim.1, h)
    }
}

/// Where the box goes at a moment, and the scale of the clip.
struct Landed {
    x: f64,
    y: f64,
    scale: f64,
}

struct Shot<'a> {
    change: Change,
    clip: &'a Clip,
    /// In radians.
    turn: f64,
    is_cropped: bool,
    is_plain: bool,
    /// What a picture has to be as large as to fill the canvas, along its own sides.
    full: Pair,
    before: Rect,
    /// The least box with the shape of the picture around the one before, and the size of the
    /// picture in it at scale 1.
    whole: Pair,
    fitted: f64,
    growth: f64,
    moments: Vec<Moment>,
    rest: Moment,
}

/// What a shot becomes that fills the picture at some moment. None for any other item.
pub(super) fn refilled(stage: &Stage, clip: &Clip, change: Change) -> Option<Object> {
    let shot = Shot::new(stage, clip, change)?;
    Some(shot.fields())
}

fn keyed_frames(clip: &Clip) -> Vec<f64> {
    let is_place = |key: &&Keyframe| {
        let mut properties = KeyProperty::ALL.iter();
        properties.any(|it| *it != KeyProperty::Opacity && it.of(key).is_some())
    };
    let moves = keys_of(&clip.item).iter().filter(is_place);
    let ends = [0.0, clip.duration - 1.0];
    let mut frames: Vec<f64> = moves.map(|key| key.frame).chain(ends).collect();
    frames.sort_by(f64::total_cmp);
    frames.dedup();
    frames
}

fn is_cropped(item: &Item) -> bool {
    mask_of(item).is_some_and(|crop| !crop.invert)
}

fn is_round_crop(item: &Item) -> bool {
    mask_of(item).is_some_and(|crop| !crop.invert && crop.shape != MaskShape::Rectangle)
}

pub(super) fn has_crop(item: &Item) -> bool {
    let mut effects = item.effects.iter().flatten();
    effects.any(|effect| effect.module == MASK)
}

/// The picture of a clip in its box, before the change.
struct Framed<'a> {
    stage: &'a Stage,
    clip: &'a Clip,
    before: Rect,
    /// The picture at scale 1.
    own: Rect,
    is_cropped: bool,
    is_tilted: bool,
}

impl Framed<'_> {
    fn moment(&self, frame: f64, is_rest: bool) -> Moment {
        let (stage, clip) = (self.stage, self.clip);
        let now = match is_rest {
            true => stage.resting_box(clip),
            false => stage.box_at(clip, frame),
        };
        let content = self.own.scaled_about(self.own.middle(), now.scale);
        let own = now.own();
        let content = Rect {
            x: content.x + own.x - self.before.x,
            y: content.y + own.y - self.before.y,
            ..content
        };
        let middle = now.area.middle();
        let from_middle = |rect: Rect| Rect {
            x: rect.x - middle.0,
            y: rect.y - middle.1,
            ..rect
        };
        let (seen, reach) = if self.is_cropped {
            let kept = kept_part(&clip.item, &now, frame, stage.project.canvas.fps);
            let kept = kept.scaled_about((0.0, 0.0), now.grown);
            let kept = Rect {
                x: kept.x - now.area.w / 2.0,
                y: kept.y - now.area.h / 2.0,
                ..kept
            };
            (kept, kept)
        } else if self.is_tilted {
            (from_middle(content), from_middle(content))
        } else {
            (from_middle(now.area.cut_to(&content)), from_middle(content))
        };
        Moment {
            frame,
            middle,
            scale: now.scale,
            seen,
            reach,
            loosened: 1.0,
        }
    }
}

/// How much the zooms on a part have to give for the whole part to be seen in the new shape.
struct Loose {
    contained: f64,
    view: Pair,
    growth: f64,
}

impl Loose {
    /// The picture still covers the canvas, and is a little larger than without the zoom. A move
    /// comes from there.
    fn share(&self, growth: f64, now: &Moment) -> f64 {
        let across = self.view.0 / (now.reach.w * self.growth);
        let down = self.view.1 / (now.reach.h * self.growth);
        let least = across.max(down).max(STILL_A_ZOOM / growth);
        self.contained.max(least).min(1.0)
    }

    fn loosen(&self, stage: &Stage, clip: &Clip, moments: &mut [Moment]) {
        let canvas = &stage.project.canvas;
        let mut zooms = zooms_of(&clip.item, clip.media.as_deref(), canvas);
        zooms.retain(|zoom| zoom.growth >= PART);
        if zooms.is_empty() {
            return;
        }
        let mut keys = keys_of(&clip.item).to_vec();
        for key in &mut keys {
            let around = |zoom: &&Zoom| zoom.from <= key.frame && key.frame <= zoom.to;
            let zoom = zooms.iter().find(around);
            let now = moments.iter().find(|it| it.frame == key.frame);
            if let (Some(zoom), Some(now), Some(scale)) = (zoom, now, key.scale) {
                let growth = scale / (zoom.view.scale / zoom.growth);
                key.scale = Some(scale * self.share(growth, now));
            }
        }
        for now in moments {
            let scale = value_at(Some(&keys), KeyProperty::Scale, now.frame, canvas.fps);
            now.loosened = scale.map_or(1.0, |scale| scale / now.scale);
        }
    }
}

impl<'a> Shot<'a> {
    fn new(stage: &Stage, clip: &'a Clip, change: Change) -> Option<Self> {
        let item = &clip.item;
        if item.item_type != ItemType::Clip || is_round_crop(item) {
            return None;
        }
        let rest = stage.resting_box(clip);
        let picture = clip.media.as_ref().and_then(|media| Size::of_media(media));
        let transform = item.transform.as_ref();
        let turn = transform
            .and_then(|it| it.rotate)
            .unwrap_or(0.0)
            .to_radians();
        let is_cropped = is_cropped(item);
        let (canvas, next) = (change.from(), change.to());
        let before = rest.own();
        let is_canvas = before.x.abs() < 1.0
            && before.y.abs() < 1.0
            && (before.w - canvas.0).abs() < 1.0
            && (before.h - canvas.1).abs() < 1.0;
        let cover = match rest.fit {
            Fit::Fill => before,
            Fit::Contain | Fit::Cover => fitted(before, Fit::Cover, picture),
        };
        let fitting = fitted(before, rest.fit, picture);
        let is_zoomed = is_keyed(item, KeyProperty::Scale);
        let is_almost = is_canvas
            && turn == 0.0
            && !is_cropped
            && (is_zoomed || rest.scale >= 1.0)
            && (fitting.w / before.w).min(fitting.h / before.h) >= ALMOST;
        let own = if is_almost { cover } else { fitting };

        let is_tilted = is_canvas && turn != 0.0 && turn.cos() > TILTED && !is_cropped;
        let framed = Framed {
            stage,
            clip,
            before,
            own,
            is_cropped,
            is_tilted,
        };
        let mut moments: Vec<Moment> = keyed_frames(clip)
            .into_iter()
            .map(|frame| framed.moment(frame, false))
            .collect();
        let view = view_of(canvas, turn);
        let full = if is_tilted { canvas } else { view };
        let filling = moments
            .iter()
            .find(|it| it.covers(it.aim(canvas, turn), full))?;
        let shape = match is_cropped {
            true => (filling.seen.w, filling.seen.h),
            false => (cover.w, cover.h),
        };
        let growth = share_of(view_of(next, turn), shape) / share_of(view, shape);
        let loose = Loose {
            contained: (next.0 / canvas.0).min(next.1 / canvas.1) / growth,
            view: view_of(next, turn),
            growth,
        };
        loose.loosen(stage, clip, &mut moments);
        let is_still = !is_keyed(item, KeyProperty::X) && !is_keyed(item, KeyProperty::Y);
        Some(Self {
            change,
            clip,
            turn,
            is_cropped,
            is_plain: is_canvas
                && is_still
                && turn == 0.0
                && !has_crop(item)
                && rest.fit != Fit::Fill,
            full,
            before,
            whole: (cover.w, cover.h),
            fitted: own.w / cover.w,
            growth,
            rest: framed.moment(0.0, true),
            moments,
        })
    }

    fn landed(&self, middle: Pair, scale: f64) -> Landed {
        Landed {
            x: hundredths(middle.0 - self.whole.0 * self.growth / 2.0),
            y: hundredths(middle.1 - self.whole.1 * self.growth / 2.0),
            scale,
        }
    }

    /// `others` are the moments at which the clip is where it is now.
    fn at<'m>(&self, now: &Moment, others: impl Iterator<Item = &'m Moment>) -> Landed {
        let next = self.change.to();
        let full = self.full;
        if is_keyed(&self.clip.item, KeyProperty::Scale) && !now.is_as_large_as(full) {
            return self.at_small(now);
        }
        let aim = now.aim(self.change.from(), self.turn);
        let growth = self.growth * now.loosened;
        let mut aimed = (aim.0 * growth, aim.1 * growth);
        if now.covers(aim, full) {
            let large = others.filter(|it| it.is_as_large_as(full));
            let reach_of = |it: &Moment| it.reach.scaled_about((0.0, 0.0), it.loosened);
            let reach = large.fold(reach_of(now), |all, it| all.cut_to(&reach_of(it)));
            aimed = self.within(aimed, &reach, view_of(next, self.turn));
        }
        let away = turned(aimed, self.turn);
        let middle = (next.0 / 2.0 - away.0, next.1 / 2.0 - away.1);
        self.landed(middle, now.scale * self.fitted * now.loosened)
    }

    /// The nearest place to look at where the picture still covers the new canvas.
    fn within(&self, (across, down): Pair, reach: &Rect, view: Pair) -> Pair {
        let nearest = |at: f64, start: f64, length: f64, view: f64| {
            let least = start * self.growth + view / 2.0;
            let most = (start + length) * self.growth - view / 2.0;
            match least > most {
                true => f64::midpoint(least, most),
                false => at.clamp(least, most),
            }
        };
        (
            nearest(across, reach.x, reach.w, view.0),
            nearest(down, reach.y, reach.h, view.1),
        )
    }

    /// A shot that grows into the picture, or leaves it as a small one.
    fn at_small(&self, now: &Moment) -> Landed {
        let seen = Rect {
            x: now.middle.0 + now.seen.x,
            y: now.middle.1 + now.seen.y,
            ..now.seen
        };
        let growth = self.change.growth(&seen);
        let to = self.change.grown(&seen, growth);
        let middle = (to.x - now.seen.x * growth, to.y - now.seen.y * growth);
        self.landed(middle, now.scale * self.fitted * growth / self.growth)
    }

    /// The moments between the keys of a property beside this one.
    fn between(&self, property: KeyProperty, frame: f64) -> impl Iterator<Item = &Moment> {
        let keys = keys_of(&self.clip.item).iter();
        let keyed = keys.filter(|key| property.of(key).is_some());
        let frames: Vec<f64> = keyed.map(|key| key.frame).collect();
        let before = frames.iter().rfind(|it| **it < frame);
        let after = frames.iter().find(|it| **it > frame);
        let from = before.copied().unwrap_or(f64::MIN);
        let to = after.copied().unwrap_or(f64::MAX);
        let moments = self.moments.iter();
        moments.filter(move |it| it.frame > from && it.frame < to)
    }

    fn key(&self, key: &Keyframe) -> Keyframe {
        let Some(now) = self.moments.iter().find(|it| it.frame == key.frame) else {
            return key.clone();
        };
        let landed = |property| self.at(now, self.between(property, key.frame));
        let start = (self.crop_start(0), self.crop_start(1));
        let rescale = |scale| rescaled(scale, scale * landed(KeyProperty::Scale).scale / now.scale);
        // A key can lie past the last frame, which is as far as a moment is looked at.
        let past = |at: f64, middle: f64, length: f64| {
            hundredths((at - (middle - length / 2.0)) * self.growth)
        };
        let past_x = |x| past(x, now.middle.0, self.before.w);
        let past_y = |y| past(y, now.middle.1, self.before.h);
        Keyframe {
            x: key.x.map(|x| landed(KeyProperty::X).x + past_x(x)),
            y: key.y.map(|y| landed(KeyProperty::Y).y + past_y(y)),
            scale: key.scale.map(rescale),
            mask_x: key.mask_x.map(|x| self.cropped(x + start.0)),
            mask_y: key.mask_y.map(|y| self.cropped(y + start.1)),
            mask_w: key.mask_w.map(|w| self.cropped(w)),
            mask_h: key.mask_h.map(|h| self.cropped(h)),
            ..key.clone()
        }
    }

    /// A length in the box, which counts at scale 1.
    fn cropped(&self, length: f64) -> f64 {
        hundredths(length * self.growth / self.taken_by_scale())
    }

    /// How much of the change the scale has made already, for what grows with it.
    fn taken_by_scale(&self) -> f64 {
        let transform = self.clip.item.transform.as_ref();
        let grows = transform.and_then(|it| it.scale_box) == Some(true);
        if grows { self.fitted } else { 1.0 }
    }

    /// From the corner of the new box to that of the old one, in lengths of the old one.
    fn crop_start(&self, side: usize) -> f64 {
        let (whole, before) = match side {
            0 => (self.whole.0, self.before.w),
            _ => (self.whole.1, self.before.h),
        };
        (whole * self.taken_by_scale() - before) / 2.0
    }

    fn crop(&self, effect: &ModuleUse) -> ModuleUse {
        let mut effect = effect.clone();
        if effect.module != MASK {
            return effect;
        }
        let mut params = effect.params.take().unwrap_or_default();
        let number = |params: &Object, key: &str| params.get(key).and_then(|it| it.as_f64());
        let places = [("x", self.crop_start(0)), ("y", self.crop_start(1))];
        for (key, start) in places {
            let at = number(&params, key).unwrap_or(0.0);
            params.insert(key.into(), self.cropped(at + start).to_value());
        }
        for (key, whole) in [("w", self.before.w), ("h", self.before.h)] {
            let length = number(&params, key).filter(|it| *it > 0.0).unwrap_or(whole);
            params.insert(key.into(), self.cropped(length).to_value());
        }
        for key in ["radius", "feather"] {
            if let Some(now) = number(&params, key) {
                params.insert(key.into(), self.cropped(now).to_value());
            }
        }
        effect.params = Some(params);
        effect
    }

    fn transform(&self) -> Transform {
        let own = self.clip.item.transform.clone();
        let own = own.unwrap_or_else(Transform::new);
        let now = self.at(&self.rest, self.moments.iter());
        let scale = rescaled(own.scale.unwrap_or(1.0), now.scale);
        let is_scaled = scale != 1.0 || is_keyed(&self.clip.item, KeyProperty::Scale);
        let own = Transform {
            fit: match own.fit {
                Some(Fit::Fill) => Some(Fit::Fill),
                _ => Some(Fit::Cover),
            },
            scale: Some(scale),
            scale_box: match is_scaled && !self.is_cropped {
                true => Some(true),
                false => own.scale_box,
            },
            radius: own.radius.map(|it| self.cropped(it)),
            ..own
        };
        if self.is_plain {
            return Transform {
                w: own.w.map(|_| self.change.to().0),
                h: own.h.map(|_| self.change.to().1),
                ..own
            };
        }
        Transform {
            x: Some(now.x),
            y: Some(now.y),
            w: Some(hundredths(self.whole.0 * self.growth)),
            h: Some(hundredths(self.whole.1 * self.growth)),
            ..own
        }
    }

    fn fields(&self) -> Object {
        let item = &self.clip.item;
        let mut set = Object::from_iter([transform_field(self.transform())]);
        if !keys_of(item).is_empty() {
            let keys = keys_of(item).iter().map(|key| self.key(key));
            set.extend([keys_field(keys.collect())]);
        }
        if let Some(effects) = &item.effects {
            let effects = effects.iter().map(|it| self.crop(it).to_value());
            set.insert("effects".into(), effects.collect());
        }
        set
    }
}

/// The number as it was when it stays, and never a hair too small.
fn rescaled(was: f64, now: f64) -> f64 {
    match (now / was - 1.0).abs() < 1e-6 {
        true => was,
        false => (now * 10_000.0 - 1e-6).ceil() / 10_000.0,
    }
}
