//! What doesn't fill the picture: panels, pictures in the picture, logos and components.

use serde_json::Value as Json;
use uncut_model::{
    Canvas, Fit, Item, ItemType, JsonField as _, Keyframe, ModuleUse, Object, Transform,
};

use super::side::Change;
use super::stage::{Clip, Stage};
use crate::clip_box::Rect;
use crate::component::{END_CARD, usual_scale};
use crate::effects::MASK;
use crate::keys::KeyProperty;
use crate::plan::item_box::{has_place, is_keyed, keys_field, keys_of, transform_field};

/// How a box grows: a panel from edge to edge with its sides, and everything else in its shape.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Growth {
    Panel,
    By(f64),
}

pub(super) struct Boxed<'a> {
    pub clip: &'a Clip,
    /// The box as its numbers say it.
    own: Rect,
    /// What shows of it. A box on another one goes along with that.
    pub base: Rect,
    pub growth: Growth,
    parent: Option<usize>,
}

fn round(rect: Rect) -> Rect {
    Rect {
        x: rect.x.round(),
        y: rect.y.round(),
        w: rect.w.round().max(1.0),
        h: rect.h.round().max(1.0),
    }
}

impl<'a> Boxed<'a> {
    fn new(stage: &Stage, clip: &'a Clip, change: Change) -> Self {
        let shown = stage.resting_box(clip);
        let base = match clip.item.item_type {
            ItemType::Component => shown.content,
            _ => shown.area.cut_to(&shown.content),
        };
        let is_scaled = shown.scale != 1.0 || is_keyed(&clip.item, KeyProperty::Scale);
        let area = if is_scaled { base } else { shown.area };
        let is_panel = is_panel(change, &area, shown.fit);
        Self {
            clip,
            own: shown.own(),
            base,
            growth: match is_panel {
                true => Growth::Panel,
                false => Growth::By(change.growth(&base)),
            },
            parent: None,
        }
    }

    pub fn is_seen_with(&self, other: &Clip) -> bool {
        self.clip.start < other.end() && other.start < self.clip.end()
    }

    /// Where what shows of the box goes when it is moved by this much before.
    pub fn base_now(&self, change: Change, (across, down): (f64, f64)) -> Rect {
        let base = Rect {
            x: self.base.x + across,
            y: self.base.y + down,
            ..self.base
        };
        match self.growth {
            Growth::By(by) => change.grown(&base, by),
            Growth::Panel => stretched(change, &base),
        }
    }

    fn own_now(&self, change: Change, by: (f64, f64)) -> Rect {
        let Growth::By(growth) = self.growth else {
            let moved = Rect {
                x: self.own.x + by.0,
                y: self.own.y + by.1,
                ..self.own
            };
            return round(stretched(change, &moved));
        };
        let base = self.base_now(change, by);
        round(Rect {
            x: base.x + (self.own.x - self.base.x) * growth,
            y: base.y + (self.own.y - self.base.y) * growth,
            w: self.own.w * growth,
            h: self.own.h * growth,
        })
    }

    fn shares(&self, change: Change) -> (f64, f64) {
        match self.growth {
            Growth::Panel => (change.across.share(), change.down.share()),
            Growth::By(share) => (share, share),
        }
    }

    pub fn fields(&self, change: Change) -> Object {
        let item = &self.clip.item;
        let now = self.own_now(change, (0.0, 0.0));
        let shares = self.shares(change);
        let mut set = Object::new();
        let own = item.transform.clone().unwrap_or_else(Transform::new);
        let moved = Transform {
            radius: own.radius.map(|it| (it * shares.0.min(shares.1)).round()),
            ..own.clone()
        };
        let is_own_size = self.growth == Growth::Panel || item.item_type != ItemType::Clip;
        let is_same_size = is_own_size && shares.0.min(shares.1) >= 1.0;
        let side = |own: Option<f64>, now: f64| own.map(|_| now);
        let transform = match is_same_size || self.growth == Growth::Panel {
            true => Transform {
                x: side(own.x, now.x),
                y: side(own.y, now.y),
                w: side(own.w, now.w),
                h: side(own.h, now.h),
                ..moved
            },
            false => Transform {
                x: Some(now.x),
                y: Some(now.y),
                w: Some(now.w),
                h: Some(now.h),
                ..moved
            },
        };
        if item.transform.is_some() || transform != own {
            set.extend([transform_field(transform)]);
        }
        if !keys_of(item).is_empty() {
            let keys = keys_of(item).iter().map(|key| self.key(change, key));
            set.extend([keys_field(keys.collect())]);
        }
        if let Some(effects) = &item.effects {
            let effects = effects.iter().map(|it| cropped(it, shares).to_value());
            set.insert("effects".into(), effects.collect());
        }
        set
    }

    fn key(&self, change: Change, key: &Keyframe) -> Keyframe {
        let (across, down) = self.shares(change);
        let moved = |x: f64, y: f64| self.own_now(change, (x, y));
        Keyframe {
            x: key.x.map(|x| moved(x - self.own.x, 0.0).x),
            y: key.y.map(|y| moved(0.0, y - self.own.y).y),
            mask_x: key.mask_x.map(|it| (it * across).round()),
            mask_y: key.mask_y.map(|it| (it * down).round()),
            mask_w: key.mask_w.map(|it| (it * across).round()),
            mask_h: key.mask_h.map(|it| (it * down).round()),
            ..key.clone()
        }
    }
}

fn is_panel(change: Change, area: &Rect, fit: Fit) -> bool {
    let fills = (
        change.across.is_filled_by(area.w),
        change.down.is_filled_by(area.h),
    );
    let is_whole = fills == (true, true) && area.x.abs() < 1.0 && area.y.abs() < 1.0;
    is_whole || fit == Fit::Cover && (fills.0 || fills.1)
}

fn stretched(change: Change, area: &Rect) -> Rect {
    let (across, down) = (change.across.share(), change.down.share());
    Rect {
        x: area.x * across,
        y: area.y * down,
        w: area.w * across,
        h: area.h * down,
    }
}

/// A crop counts in pixels of the box.
fn cropped(effect: &ModuleUse, (across, down): (f64, f64)) -> ModuleUse {
    let mut effect = effect.clone();
    let params = effect.params.as_mut();
    if let Some(params) = params.filter(|_| effect.module == MASK) {
        let small = across.min(down);
        for (key, share) in [
            ("x", across),
            ("y", down),
            ("w", across),
            ("h", down),
            ("radius", small),
            ("feather", small),
        ] {
            if let Some(now) = params.get(key).and_then(Json::as_f64) {
                params.insert(key.into(), (now * share).round().to_value());
            }
        }
    }
    effect
}

pub(super) fn holds(outer: &Rect, inner: &Rect) -> bool {
    inner.x >= outer.x - 1.0
        && inner.y >= outer.y - 1.0
        && inner.x + inner.w <= outer.x + outer.w + 1.0
        && inner.y + inner.h <= outer.y + outer.h + 1.0
}

fn overlap(one: &Rect, other: &Rect) -> bool {
    let shared = one.cut_to(other);
    shared.w > 1.0 && shared.h > 1.0
}

/// A picture on a component, such as the screen of a phone, keeps its place on it.
fn with_parents(mut boxes: Vec<Boxed>) -> Vec<Boxed> {
    let is_inside = |inner: &Boxed, outer: &Boxed| {
        inner.clip.item.item_type == ItemType::Clip
            && outer.clip.item.item_type == ItemType::Component
            && matches!((inner.growth, outer.growth), (Growth::By(_), Growth::By(_)))
            && outer.is_seen_with(inner.clip)
            && holds(&outer.base, &inner.base)
    };
    let parents: Vec<Option<usize>> = boxes
        .iter()
        .map(|it| boxes.iter().position(|outer| is_inside(it, outer)))
        .collect();
    for (index, parent) in parents.into_iter().enumerate() {
        if let Some(parent) = parent {
            boxes[index].base = boxes[parent].base;
            boxes[index].parent = Some(parent);
        }
    }
    boxes
}

/// Boxes side by side stay side by side: those that would grow into each other keep their share of
/// the canvas.
fn keep_apart(change: Change, boxes: &mut [Boxed]) {
    let small = Growth::By(change.smallest());
    let still = (0.0, 0.0);
    let grown: Vec<Rect> = boxes.iter().map(|it| it.base_now(change, still)).collect();
    for first in 0..boxes.len() {
        for second in first + 1..boxes.len() {
            let (one, other) = (&boxes[first], &boxes[second]);
            let is_new = one.is_seen_with(other.clip)
                && !overlap(&one.base, &other.base)
                && overlap(&grown[first], &grown[second]);
            for index in [first, second] {
                if is_new && boxes[index].growth != Growth::Panel {
                    boxes[index].growth = small;
                }
            }
        }
    }
    for index in 0..boxes.len() {
        if let Some(parent) = boxes[index].parent {
            boxes[index].growth = boxes[parent].growth;
        }
    }
}

/// The boxes of these clips and components.
pub(super) fn boxes_of<'a>(
    stage: &Stage,
    change: Change,
    clips: impl Iterator<Item = &'a Clip>,
) -> Vec<Boxed<'a>> {
    let has_box = |clip: &&Clip| {
        matches!(clip.item.item_type, ItemType::Clip | ItemType::Component) && has_place(&clip.item)
    };
    let boxes = clips.filter(has_box);
    let boxes = boxes.map(|clip| Boxed::new(stage, clip, change)).collect();
    let mut boxes = with_parents(boxes);
    keep_apart(change, &mut boxes);
    boxes
}

/// What an end card writes, and how large each text is at the size 1.
const CARD_TEXTS: [(&str, f64); 3] = [("title", 92.0), ("code", 40.0), ("url", 32.0)];
/// The smallest text that reads on a phone, where the shorter side is 1080.
const SMALLEST: f64 = 28.0;

/// An end card gets the size for this shape: one without a size of its own the usual one, and
/// another its own share of that. On a tall picture all of its texts can be read.
pub(super) fn sized(item: &Item, now: &Canvas, next: &Canvas) -> Option<(String, Json)> {
    let component = item.component.as_deref()?;
    let mut props = item.props.clone().unwrap_or_default();
    let own = props.get("size").and_then(Json::as_f64);
    let usual = usual_scale(component, next);
    let size = match own {
        None => usual?,
        Some(own) if component == END_CARD => {
            let share = own / usual_scale(component, now).unwrap_or(1.0);
            let size = share * usual.unwrap_or(1.0);
            let least = match next.height > next.width && now.height <= now.width {
                true => least_size(&props),
                false => 0.0,
            };
            (size.max(least) * 100.0).round() / 100.0
        }
        Some(_) => return None,
    };
    props.insert("size".into(), size.to_value());
    Some(("props".into(), Json::Object(props)))
}

fn least_size(props: &Object) -> f64 {
    let is_shown = |name: &str| {
        let text = props.get(name).and_then(Json::as_str);
        text.is_some_and(|text| !text.trim().is_empty())
    };
    let shown = CARD_TEXTS.iter().filter(|(name, _)| is_shown(name));
    let sizes = shown.map(|(_, size)| SMALLEST / size);
    sizes.fold(0.0, f64::max)
}
