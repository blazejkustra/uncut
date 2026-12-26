use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;
use uncut_model::{Frame, GainKey, Item, JsonField, Keyframe, Object, TimedModule};

/// The fields that give an item another length: `fields` with its new timing, volume and box keys
/// and animations scaled by `ratio`, and fades kept within the length.
pub fn retime_set(item: &Item, duration: Frame, fields: Object, ratio: f64) -> Object {
    let scaled = |frames: Frame| f64::min(duration, round(frames * ratio));
    let mut set = fields;
    set.insert("duration".to_owned(), json::number(duration));
    if let Some(keys) = item.keys.as_ref().filter(|keys| !keys.is_empty()) {
        let keys = keys.iter().map(|key| Keyframe {
            frame: scaled(key.frame),
            ..key.clone()
        });
        set.insert("keys".to_owned(), keys.collect::<Vec<_>>().to_value());
    }
    if let Some(keys) = item.gain_keys.as_ref().filter(|keys| !keys.is_empty()) {
        let keys = keys.iter().map(|key| GainKey {
            frame: scaled(key.frame),
            ..key.clone()
        });
        set.insert("gainKeys".to_owned(), keys.collect::<Vec<_>>().to_value());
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

fn positive(frames: Frame) -> Value {
    if frames > 0.0 {
        json::number(frames)
    } else {
        Value::Null
    }
}
