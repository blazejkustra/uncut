//! Where an item is in the picture, and the keys of its place, size and opacity.

use uncut_core::keys::KeyProperty;
use uncut_core::scaling::{is_scaled, scaled_with_its_box};
use uncut_model::{Fit, Item, ItemType, JsonField as _, Keyframe, Object, Transform};

use serde_json::Value as Json;

use super::super::board::{Board, Clip};
use super::item::set_item;
use super::{Plan, Planned, placed};
use crate::values::{Value, local_frame, mask_property, picture_box, read, text_look};

/// Up to two decimals, as the interface shows no more.
fn rounded(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn key_value(key: &Keyframe, property: KeyProperty) -> Option<f64> {
    match property {
        KeyProperty::X => key.x,
        KeyProperty::Y => key.y,
        KeyProperty::Scale => key.scale,
        KeyProperty::Opacity => key.opacity,
        KeyProperty::MaskX => key.mask_x,
        KeyProperty::MaskY => key.mask_y,
        KeyProperty::MaskW => key.mask_w,
        KeyProperty::MaskH => key.mask_h,
    }
}

fn field_of(key: &mut Keyframe, property: KeyProperty) -> &mut Option<f64> {
    match property {
        KeyProperty::X => &mut key.x,
        KeyProperty::Y => &mut key.y,
        KeyProperty::Scale => &mut key.scale,
        KeyProperty::Opacity => &mut key.opacity,
        KeyProperty::MaskX => &mut key.mask_x,
        KeyProperty::MaskY => &mut key.mask_y,
        KeyProperty::MaskW => &mut key.mask_w,
        KeyProperty::MaskH => &mut key.mask_h,
    }
}

pub fn keys_of(item: &Item) -> &[Keyframe] {
    item.keys.as_deref().unwrap_or_default()
}

/// A graphic fills the picture and has no keys, whatever its file says. Its elements move instead.
pub fn has_place(item: &Item) -> bool {
    item.item_type != ItemType::Graphic
}

pub fn is_keyed(item: &Item, property: KeyProperty) -> bool {
    let mut keys = keys_of(item).iter();
    has_place(item) && keys.any(|key| key_value(key, property).is_some())
}

pub(super) fn with_key(
    keys: &[Keyframe],
    property: KeyProperty,
    frame: f64,
    value: f64,
) -> Vec<Keyframe> {
    let mut keys = keys.to_vec();
    let at = keys.iter().rposition(|key| key.frame == frame);
    let at = at.unwrap_or_else(|| {
        let at = keys.partition_point(|key| key.frame < frame);
        keys.insert(at, Keyframe::new(frame));
        at
    });
    *field_of(&mut keys[at], property) = Some(value);
    keys
}

/// A key left without a value goes too.
pub(super) fn without_key(keys: &[Keyframe], property: KeyProperty, frame: f64) -> Vec<Keyframe> {
    let mut keys = keys.to_vec();
    for key in keys.iter_mut().filter(|key| key.frame == frame) {
        *field_of(key, property) = None;
    }
    let has_value = |key: &Keyframe| {
        KeyProperty::ALL
            .iter()
            .any(|it| key_value(key, *it).is_some())
    };
    keys.retain(has_value);
    keys
}

pub(super) fn keys_field(keys: Vec<Keyframe>) -> (String, Json) {
    let keys = match keys.is_empty() {
        true => Json::Null,
        false => keys.to_value(),
    };
    ("keys".to_string(), keys)
}

pub(super) fn transform_field(mut transform: Transform) -> (String, Json) {
    let usual = |value: &mut Option<f64>, default: f64| {
        *value = value.filter(|it| *it != default);
    };
    usual(&mut transform.scale, 1.0);
    usual(&mut transform.opacity, 1.0);
    usual(&mut transform.radius, 0.0);
    usual(&mut transform.rotate, 0.0);
    transform.fit = transform.fit.filter(|fit| *fit != Fit::Contain);
    let transform = transform.to_value();
    let is_empty = transform.as_object().is_none_or(Object::is_empty);
    let transform = if is_empty { Json::Null } else { transform };
    ("transform".to_string(), transform)
}

pub(super) fn is_text(clip: &Clip) -> bool {
    matches!(clip.item.item_type, ItemType::Text | ItemType::Captions)
}

/// What a key or the transform keeps for a number the interface shows.
fn kept(value: Value, now: f64) -> f64 {
    match value {
        Value::Scale => rounded(now / 100.0).clamp(0.05, 20.0),
        Value::Opacity => rounded(now / 100.0).clamp(0.0, 1.0),
        Value::Rotation => rounded(now),
        _ => now.round(),
    }
}

/// Writes the box as it shows, so that moving it changes nothing else about it.
pub(super) fn with_whole_box(board: &Board, clip: &Clip, transform: &mut Transform) {
    if is_text(clip) {
        let place = text_look(board, &clip.item).place;
        (transform.x, transform.y) = (Some(place.x.round()), Some(place.y.round()));
        transform.w = place.w.map(f64::round);
        return;
    }
    let unkeyed = Clip {
        item: std::sync::Arc::new(Item {
            keys: None,
            ..(*clip.item).clone()
        }),
        ..clip.clone()
    };
    let area = picture_box(board, &unkeyed, clip.start).own();
    transform.x = Some(area.x.round());
    transform.y = Some(area.y.round());
    transform.w = Some(area.w.round());
    transform.h = Some(area.h.round());
}

/// The same change, with a scale that takes the box along where nobody asked for another one.
pub(super) fn with_scaling_box(board: &Board, clip: &Clip, mut set: Object) -> Object {
    let own = &clip.item;
    let mut after = (**own).clone();
    if let Some(transform) = set.get("transform") {
        after.transform = Transform::from_value(transform.clone()).ok();
    }
    if let Some(keys) = set.get("keys") {
        after.keys = Vec::from_value(keys.clone()).ok();
    }
    let canvas = &board.project.canvas;
    let scaled = scaled_with_its_box(canvas, clip.media.as_deref(), Some(own), &after);
    set.extend(scaled.map(transform_field));
    set
}

/// Whether the scale of a clip zooms its picture in a box that stays, once it has one.
pub fn zooms_inside(clip: &Clip) -> Option<bool> {
    let is_clip = clip.item.item_type == ItemType::Clip && is_scaled(&clip.item);
    let transform = clip.item.transform.as_ref();
    is_clip.then(|| transform.and_then(|it| it.scale_box) != Some(true))
}

pub fn set_zooms_inside(board: &Board, id: &str, is_inside: bool) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut transform = clip.item.transform.clone().unwrap_or_else(Transform::new);
    transform.scale_box = Some(!is_inside);
    let set = Object::from_iter([transform_field(transform)]);
    set_item(board, id, set, format!("Scale of {}", clip.name))
}

/// A value with keys changes at the playhead, the others change for the whole item.
pub fn set_box(board: &Board, id: &str, value: Value, now: f64, frame: f64) -> Planned {
    let clip = board.at(placed(board, id)?);
    let summary = format!("{} of {}", value.name(), clip.name);
    let now = kept(value, now);
    let property = value.key_property();
    if let Some(property) = property.filter(|it| is_keyed(&clip.item, *it)) {
        let keys = with_key(keys_of(&clip.item), property, local_frame(clip, frame), now);
        let set = with_scaling_box(board, clip, Object::from_iter([keys_field(keys)]));
        return set_item(board, id, set, summary);
    }
    let mut transform = clip.item.transform.clone().unwrap_or_else(Transform::new);
    if matches!(value, Value::X | Value::Y | Value::Width | Value::Height) {
        with_whole_box(board, clip, &mut transform);
    }
    match value {
        Value::X => transform.x = Some(now),
        Value::Y => transform.y = Some(now),
        Value::Width if is_text(clip) => transform.w = Some(now).filter(|it| *it > 1.0),
        Value::Width => transform.w = Some(now.max(1.0)),
        Value::Height => transform.h = Some(now.max(1.0)),
        Value::Scale => transform.scale = Some(now),
        Value::Opacity => transform.opacity = Some(now),
        Value::Rotation => transform.rotate = Some(now),
        Value::Radius => transform.radius = Some(now.max(0.0)),
        _ => return Err("That value isn't one of the picture's.".into()),
    }
    let set = Object::from_iter([transform_field(transform)]);
    set_item(board, id, with_scaling_box(board, clip, set), summary)
}

pub fn set_fit(board: &Board, id: &str, fit: Fit) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut transform = clip.item.transform.clone().unwrap_or_else(Transform::new);
    transform.fit = Some(fit);
    let set = Object::from_iter([transform_field(transform)]);
    set_item(board, id, set, format!("Fit {}", clip.name))
}

/// Back to the whole canvas, without keys. The keys of a crop stay.
pub fn reset_box(board: &Board, id: &str) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut keys = keys_of(&clip.item).to_vec();
    for property in [
        KeyProperty::X,
        KeyProperty::Y,
        KeyProperty::Scale,
        KeyProperty::Opacity,
    ] {
        let frames: Vec<f64> = keys.iter().map(|key| key.frame).collect();
        for frame in frames {
            keys = without_key(&keys, property, frame);
        }
    }
    let set = Object::from_iter([("transform".to_string(), Json::Null), keys_field(keys)]);
    set_item(board, id, set, format!("Reset {}", clip.name))
}

/// The property an item's value is keyed by, a crop's included.
pub fn property_of(value: Value) -> Option<KeyProperty> {
    match value {
        Value::Effect(param) if param.module == crate::values::effects::MASK => {
            mask_property(param.key)
        }
        _ => value.key_property(),
    }
}

/// A key at the playhead with the value it has there, or none if there is one.
pub fn toggle_key(board: &Board, id: &str, value: Value, frame: f64) -> Planned {
    let clip = board.at(placed(board, id)?);
    let property = property_of(value).filter(|_| has_place(&clip.item));
    let property = property.ok_or("That value has no keys.")?;
    if !is_text(clip) {
        return board.desk().toggle_key(id, property, frame).map(Plan::from);
    }
    if !clip.holds(frame) {
        return Err("Move the playhead over the item to add a key.".into());
    }
    let local = local_frame(clip, frame);
    let keys = keys_of(&clip.item);
    let mut here = keys.iter().filter(|key| key.frame == local);
    let is_here = here.any(|key| key_value(key, property).is_some());
    let (keys, verb) = match is_here {
        true => (without_key(keys, property, local), "Remove"),
        false => {
            let now = kept(value, read(board, clip, value, frame));
            (with_key(keys, property, local, now), "Add")
        }
    };
    let summary = format!("{verb} a key for {}", value.name().to_lowercase());
    set_item(board, id, Object::from_iter([keys_field(keys)]), summary)
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use serde_json::json;

    fn first_shot(board: &Board) -> &Clip {
        &board.lanes[board.main().unwrap()].clips[0]
    }

    #[test]
    fn a_move_writes_the_whole_box_and_a_zoom_only_itself() {
        let board = sample();
        let id = first_shot(&board).id();
        let moved = set_box(&board, id, Value::X, 40.0, 0.0).unwrap();
        let transform = &sent(&moved)[0]["set"]["transform"];
        assert_eq!(transform["x"], 40);
        assert!(transform["w"].as_f64().unwrap() > 0.0);
        let zoomed = set_box(&board, id, Value::Scale, 150.0, 0.0).unwrap();
        assert_eq!(
            sent(&zoomed)[0]["set"],
            json!({ "transform": { "scale": 1.5, "scaleBox": true } })
        );
        assert!(
            set_box(&board, id, Value::Scale, 100.0, 0.0)
                .unwrap()
                .ops
                .is_empty()
        );
    }

    #[test]
    fn a_transform_keeps_its_other_values() {
        let board = sample();
        let id = first_shot(&board).id();
        let round = set_box(&board, id, Value::Radius, 24.0, 0.0).unwrap();
        let board = round.preview(&board);
        let zoomed = set_box(&board, id, Value::Scale, 150.0, 0.0).unwrap();
        assert_eq!(
            sent(&zoomed)[0]["set"]["transform"],
            json!({ "scale": 1.5, "scaleBox": true, "radius": 24 })
        );
    }
}
