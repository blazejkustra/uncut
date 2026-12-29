use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;
use uncut_model::{Frame, GainKey, Item, JsonField, Keyframe, Object, TimedModule};

use crate::edit::{box_keys_to, gain_keys_to, scaled_key};
use crate::keys::KeyProperty;

/// How the time of an item changes.
#[derive(Clone, Copy, Debug)]
pub struct Retiming {
    pub duration: Frame,
    /// What its keys and animations are scaled by. What then lies past the end is cut off.
    pub ratio: f64,
    pub fps: f64,
}

/// The fields that give an item another length: `fields` with its new timing, volume and box keys
/// and animations scaled, and fades kept within the length.
pub fn retime_set(item: &Item, fields: Object, to: Retiming) -> Object {
    let Retiming {
        duration,
        ratio,
        fps,
    } = to;
    let whole = round(item.duration * ratio);
    let scaled = |frames: Frame| f64::min(duration, round(frames * ratio));
    let mut set = fields;
    set.insert("duration".to_owned(), json::number(duration));
    if let Some(keys) = item.keys.as_ref().filter(|keys| !keys.is_empty()) {
        let keys = moved_keys(keys, |frame| scaled_key(frame, ratio, duration));
        let keys = box_keys_to(keys, duration, fps, whole);
        set.insert("keys".to_owned(), keys.to_value());
    }
    if let Some(keys) = item.gain_keys.as_ref().filter(|keys| !keys.is_empty()) {
        let mut moved: Vec<GainKey> = Vec::new();
        for key in keys {
            let frame = scaled_key(key.frame, ratio, duration);
            moved.pop_if(|last| last.frame == frame);
            moved.push(GainKey {
                frame,
                ..key.clone()
            });
        }
        let keys = gain_keys_to(moved, duration);
        set.insert("gainKeys".to_owned(), keys.to_value());
    }
    if let Some(animation) = &item.animation {
        let slots = animation.iter().map(|(slot, animation)| {
            let animation = TimedModule {
                duration: f64::max(1.0, scaled(animation.duration)),
                ..animation.clone()
            };
            (slot.clone(), animation)
        });
        let slots: IndexMap<_, _> = slots.collect();
        set.insert("animation".to_owned(), slots.to_value());
    }
    let fade_in = item.fade_in.map(|fade| f64::min(fade, duration));
    let rest = duration - fade_in.unwrap_or(0.0);
    let fade_out = item.fade_out.map(|fade| f64::min(fade, rest));
    for (key, fade) in [("fadeIn", fade_in), ("fadeOut", fade_out)] {
        if let Some(fade) = fade {
            set.insert(key.to_owned(), positive(fade));
        }
    }
    set
}

/// Keys at other frames. Of those that come together on one, the last counts.
pub(crate) fn moved_keys(keys: &[Keyframe], to: impl Fn(Frame) -> Frame) -> Vec<Keyframe> {
    let mut moved: Vec<Keyframe> = Vec::new();
    let mut was = f64::NAN;
    for key in keys {
        let mut now = Keyframe {
            frame: to(key.frame),
            ..key.clone()
        };
        if let Some(last) = moved.pop_if(|last| last.frame == now.frame && key.frame != was) {
            for property in KeyProperty::ALL {
                if let (None, Some(value)) = (property.of(&now), property.of(&last)) {
                    property.set(&mut now, value);
                }
            }
        }
        was = key.frame;
        moved.push(now);
    }
    moved
}

fn positive(frames: Frame) -> Value {
    if frames > 0.0 {
        json::number(frames)
    } else {
        Value::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_come_together_become_one_with_the_last_values() {
        let key = |frame: f64, x: Option<f64>, scale: Option<f64>| Keyframe {
            x,
            scale,
            ..Keyframe::new(frame)
        };
        let keys = [
            key(0.0, Some(1.0), Some(1.0)),
            key(1.0, None, Some(1.2)),
            key(2.0, Some(3.0), Some(1.4)),
            key(8.0, Some(4.0), None),
            key(8.0, None, Some(2.0)),
        ];
        let moved = moved_keys(&keys, |frame| (frame / 2.0).round());
        let wanted = [
            key(0.0, Some(1.0), Some(1.0)),
            key(1.0, Some(3.0), Some(1.4)),
            key(4.0, Some(4.0), None),
            key(4.0, None, Some(2.0)),
        ];
        assert_eq!(moved, wanted);
    }
}
