//! An item put somewhere else in the picture, at another size or turned, as one change.

use uncut_core::keys::KeyProperty;
use uncut_core::plan::{is_keyed, keys_field, keys_of, transform_field};
use uncut_model::{JsonField as _, Object, Transform};

use super::super::board::{Board, Clip};
use super::boxes::{is_text, with_key, with_scaling_box, with_whole_box};
use super::item::set_item;
use super::{Planned, placed};
use crate::values::local_frame;

/// Where an item goes, in canvas pixels and degrees. None leaves a number as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub turn: Option<f64>,
    /// Of a text's letters.
    pub size: Option<f64>,
}

/// To tenths, since a text of a small size grows in smaller steps than whole pixels.
fn tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// A place with keys changes at the playhead, everything else for the whole item.
pub fn put(board: &Board, id: &str, to: &Placement, frame: f64, verb: &str) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut transform = clip.item.transform.clone().unwrap_or_else(Transform::new);
    if (to.x, to.y, to.w, to.h) != (None, None, None, None) {
        with_whole_box(board, clip, &mut transform);
    }
    let mut keys = keys_of(&clip.item).to_vec();
    let local = local_frame(clip, frame);
    for (property, value, own) in [
        (KeyProperty::X, to.x, &mut transform.x),
        (KeyProperty::Y, to.y, &mut transform.y),
    ] {
        let Some(value) = value.map(f64::round) else {
            continue;
        };
        if is_keyed(&clip.item, property) {
            keys = with_key(&keys, property, local, value);
        } else {
            *own = Some(value);
        }
    }
    let side = |side: f64| side.round().max(1.0);
    transform.w = to.w.map(side).or(transform.w);
    transform.h = to.h.map(side).or(transform.h);
    transform.rotate = to.turn.or(transform.rotate);
    let mut set = Object::from_iter([transform_field(transform), keys_field(keys)]);
    if let Some(size) = to.size.filter(|_| is_text(clip)) {
        set.extend([style_with_size(clip, size)]);
    }
    let set = with_scaling_box(board, clip, set);
    set_item(board, id, set, format!("{verb} {}", clip.name))
}

fn style_with_size(clip: &Clip, size: f64) -> (String, serde_json::Value) {
    let mut style = clip.item.style.clone().unwrap_or_default();
    style.insert("size".to_string(), tenths(size.max(1.0)).to_value());
    ("style".to_string(), style.into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::super::toggle_key;
    use super::*;
    use crate::values::Value;

    #[test]
    fn a_place_goes_to_its_keys_and_a_turn_to_the_whole_item() {
        let board = sample();
        let id = board.lanes[board.main().unwrap()].clips[0].id().to_string();
        let to = Placement {
            x: Some(40.4),
            y: Some(10.0),
            turn: Some(15.0),
            ..Placement::default()
        };
        let plain = put(&board, &id, &to, 0.0, "Move").unwrap();
        let transform = &sent(&plain)[0]["set"]["transform"];
        assert_eq!(
            (&transform["x"], &transform["y"], &transform["rotate"]),
            (&json!(40), &json!(10), &json!(15))
        );
        let keyed = toggle_key(&board, &id, Value::X, 0.0).unwrap();
        let board = keyed.preview(&board);
        let moved = put(&board, &id, &to, 0.0, "Move").unwrap();
        let set = &sent(&moved)[0]["set"];
        assert_eq!(set["keys"], json!([{ "frame": 0, "x": 40 }]));
        assert_ne!(set["transform"]["x"], json!(40));
        assert_eq!(set["transform"]["y"], json!(10));
    }
}
