//! Where an item is in the picture, and the fields that say it.

use serde_json::Value;
use uncut_model::{Canvas, Fit, Frame, Item, ItemType, JsonField, Keyframe, Media, Transform};

use crate::clip_box::{ClipBox, Rect, Size};
use crate::component::component_box;
use crate::effects::mask_of;
use crate::keys::KeyProperty;

pub fn keys_of(item: &Item) -> &[Keyframe] {
    item.keys.as_deref().unwrap_or_default()
}

/// A graphic fills the picture and has no keys, whatever its file says. Its elements move instead.
pub fn has_place(item: &Item) -> bool {
    item.item_type != ItemType::Graphic
}

pub fn is_keyed(item: &Item, property: KeyProperty) -> bool {
    let mut keys = keys_of(item).iter();
    has_place(item) && keys.any(|key| property.of(key).is_some())
}

/// The box of a clip or a component at one of its frames.
pub fn item_box(item: &Item, media: Option<&Media>, canvas: &Canvas, local: Frame) -> ClipBox {
    if let Some(component) = component_box(item, canvas, local) {
        return component;
    }
    let rest = Transform::new();
    let transform = item.transform.as_ref().unwrap_or(&rest);
    let picture = media.and_then(Size::of_media);
    let keys = item.keys.as_deref().filter(|_| has_place(item));
    ClipBox::at(transform, keys, canvas, picture, local)
}

/// The part of its box that a crop keeps, from the corner of the box as its numbers say it.
pub(super) fn kept_part(item: &Item, shown: &ClipBox, local: f64, fps: f64) -> Rect {
    let room = shown.visible_part();
    let own = shown.own();
    let area = Size {
        width: own.w,
        height: own.h,
    };
    let crop = mask_of(item).map(|crop| crop.at(item.keys.as_deref(), local, area, fps));
    let kept = crop.map(|crop| {
        let window = Rect {
            x: crop.x,
            y: crop.y,
            w: crop.w,
            h: crop.h,
        };
        window.cut_to(&room)
    });
    kept.filter(|it| it.w >= 1.0 && it.h >= 1.0).unwrap_or(room)
}

/// The field for an edit. No keys take it away.
pub fn keys_field(keys: Vec<Keyframe>) -> (String, Value) {
    let keys = match keys.is_empty() {
        true => Value::Null,
        false => keys.to_value(),
    };
    ("keys".to_string(), keys)
}

/// The field for an edit, without what is usual anyway.
pub fn transform_field(mut transform: Transform) -> (String, Value) {
    let usual = |value: &mut Option<f64>, default: f64| {
        *value = value.filter(|it| *it != default);
    };
    usual(&mut transform.scale, 1.0);
    usual(&mut transform.opacity, 1.0);
    usual(&mut transform.radius, 0.0);
    usual(&mut transform.rotate, 0.0);
    transform.fit = transform.fit.filter(|fit| *fit != Fit::Contain);
    let transform = transform.to_value();
    let is_empty = transform.as_object().is_none_or(serde_json::Map::is_empty);
    let transform = if is_empty { Value::Null } else { transform };
    ("transform".to_string(), transform)
}
