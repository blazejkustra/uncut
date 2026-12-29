//! Whether the scale of a clip is that of its box, or zooms inside a box that stays.

use uncut_model::{Canvas, Fit, Frame, Item, ItemType, Keyframe, Media, Transform};

use crate::clip_box::{ClipBox, Rect, Size, fitted, resting_area};
use crate::effects::mask_of;
use crate::keys::KeyProperty;

/// Canvas pixels that nobody sees.
const UNSEEN: f64 = 0.5;

pub fn is_scaled(item: &Item) -> bool {
    let own = item.transform.as_ref().and_then(|it| it.scale);
    let mut keys = item.keys.iter().flatten();
    own.is_some_and(|scale| scale != 1.0) || keys.any(|key| key.scale.is_some())
}

/// The transform of a changed clip whose scale is that of its box from now on. None when it says so
/// itself, when the box is a window that cuts its picture, and when the clip was already shown in
/// another way before.
pub fn scaled_with_its_box(
    canvas: &Canvas,
    media: Option<&Media>,
    before: Option<&Item>,
    after: &Item,
) -> Option<Transform> {
    let transform = after.transform.clone().unwrap_or_else(Transform::new);
    if after.item_type != ItemType::Clip || transform.scale_box.is_some() || !is_scaled(after) {
        return None;
    }
    let picture = media.and_then(Size::of_media);
    let grows = match before {
        None => !is_window(&transform, canvas, picture),
        Some(before) if scales_box(before) => true,
        Some(before) => {
            looks_the_same(before, canvas, picture) && !is_window(&transform, canvas, picture)
        }
    };
    grows.then_some(Transform {
        scale_box: Some(true),
        ..transform
    })
}

/// Whether the box of a clip may grow with its scale from now on.
pub(crate) fn can_scale_box(item: &Item, canvas: &Canvas, picture: Option<Size>) -> bool {
    scales_box(item) || looks_the_same(item, canvas, picture)
}

fn scales_box(item: &Item) -> bool {
    let transform = item.transform.as_ref();
    transform.and_then(|it| it.scale_box) == Some(true)
}

/// A box in the picture that shows only a part of the clip: half of a split, or a phone's screen.
fn is_window(transform: &Transform, canvas: &Canvas, picture: Option<Size>) -> bool {
    if transform.fit != Some(Fit::Cover) || (transform.w, transform.h) == (None, None) {
        return false;
    }
    let area = resting_area(transform, canvas, picture);
    let cut = fitted(area, Fit::Cover, picture);
    let is_cut = cut.w > area.w + UNSEEN || cut.h > area.h + UNSEEN;
    let is_round = transform.radius.is_some_and(|radius| radius > 0.0);
    let is_smaller = area.w < canvas.width - UNSEEN || area.h < canvas.height - UNSEEN;
    is_smaller && (is_cut || is_round)
}

fn moves_or_scales(key: &Keyframe) -> bool {
    let properties = [KeyProperty::X, KeyProperty::Y, KeyProperty::Scale];
    properties.iter().any(|it| it.of(key).is_some())
}

/// Whether nobody sees if the box of this clip grows with its scale.
fn looks_the_same(item: &Item, canvas: &Canvas, picture: Option<Size>) -> bool {
    if !is_scaled(item) {
        return true;
    }
    let transform = item.transform.clone().unwrap_or_else(Transform::new);
    let is_plain = transform.radius.unwrap_or(0.0) == 0.0
        && transform.rotate.unwrap_or(0.0) == 0.0
        && mask_of(item).is_none();
    let growing = Transform {
        scale_box: Some(true),
        ..transform.clone()
    };
    let seen = |transform: &Transform, frame: Frame| {
        let shown = ClipBox::at(transform, item.keys.as_deref(), canvas, picture, frame);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: canvas.width,
            h: canvas.height,
        };
        whole.cut_to(&shown.area).cut_to(&shown.content)
    };
    let keys = item
        .keys
        .iter()
        .flatten()
        .filter(|key| moves_or_scales(key));
    let mut frames = keys.map(|key| key.frame).chain([0.0]);
    is_plain && frames.all(|frame| is_near(&seen(&transform, frame), &seen(&growing, frame)))
}

fn is_near(one: &Rect, other: &Rect) -> bool {
    let is_nothing = |it: &Rect| it.w <= 0.0 || it.h <= 0.0;
    let differences = [
        one.x - other.x,
        one.y - other.y,
        one.w - other.w,
        one.h - other.h,
    ];
    (is_nothing(one) && is_nothing(other)) || differences.iter().all(|it| it.abs() <= UNSEEN)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::JsonField as _;

    use super::*;

    fn clip(transform: Value, keys: Value) -> Item {
        let item = json!({
            "id": "a", "type": "clip", "duration": 60, "transform": transform, "keys": keys,
        });
        Item::from_value(item).unwrap()
    }

    #[test]
    fn a_zoomed_clip_grows_unless_it_would_look_different_or_shows_through_a_window() {
        let canvas = json!({ "width": 1920, "height": 1080, "fps": 30 });
        let canvas = Canvas::from_value(canvas).unwrap();
        let media = json!({
            "id": "m", "kind": "video", "name": "m", "path": "m.mp4",
            "probe": { "width": 3840, "height": 2160 },
        });
        let media = Media::from_value(media).unwrap();
        let grows = |before: Option<&Item>, after: &Item| {
            scaled_with_its_box(&canvas, Some(&media), before, after).is_some()
        };
        let none = || json!([]);
        let zoomed = clip(json!({ "scale": 2 }), none());
        let moved = clip(
            json!({ "scale": 2, "x": -300, "w": 1920, "h": 1080 }),
            none(),
        );
        assert!(grows(None, &zoomed));
        assert!(grows(Some(&zoomed), &moved));
        assert!(!grows(Some(&moved), &zoomed), "it was cut off in its box");
        assert!(grows(Some(&clip(json!({ "x": 40 }), none())), &moved));

        let pushed = clip(
            json!({}),
            json!([{ "frame": 0, "scale": 1 }, { "frame": 50, "scale": 2 }]),
        );
        assert!(grows(Some(&pushed), &pushed));
        let small = json!({ "x": 100, "y": 100, "w": 480, "h": 270, "scale": 1.5 });
        assert!(grows(None, &clip(small.clone(), none())));
        assert!(!grows(
            Some(&clip(small.clone(), none())),
            &clip(small, none())
        ));
        let half = json!({ "x": 0, "y": 0, "w": 960, "h": 1080, "fit": "cover", "scale": 1.5 });
        assert!(!grows(None, &clip(half, none())));
        let told = json!({ "scale": 1.5, "scaleBox": false });
        assert!(!grows(None, &clip(told, none())));
    }
}
