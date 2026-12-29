//! What stays of an item that ends sooner. Its curves keep the values they had at the new end.

use uncut_compat::number::round;
use uncut_model::{Frame, GainKey, Item, JsonField, Keyframe};

use super::cut::{keys_to, with_cut_level};
use super::cut_keys::with_cut_key;
use crate::plan::fields::Fields;

/// Box keys up to a new end. `whole` is where the item ended before.
pub(crate) fn box_keys_to(
    keys: Vec<Keyframe>,
    end: Frame,
    fps: f64,
    whole: Frame,
) -> Vec<Keyframe> {
    if keys.iter().all(|key| key.frame <= end) {
        return keys;
    }
    keys_to(with_cut_key(&keys, end, fps, whole), end)
}

/// Volume keys up to a new end.
pub(crate) fn gain_keys_to(keys: Vec<GainKey>, end: Frame) -> Vec<GainKey> {
    if keys.iter().all(|key| key.frame <= end) {
        return keys;
    }
    keys_to(with_cut_level(keys, end), end)
}

/// The frame of a key when the time of its item is scaled to `duration`. What the rounding of the
/// length takes off isn't a cut.
pub(crate) fn scaled_key(frame: Frame, ratio: f64, duration: Frame) -> Frame {
    let scaled = round(frame * ratio);
    if scaled <= duration + 1.0 {
        scaled.min(duration)
    } else {
        scaled
    }
}

/// Shortens the fades and animations of an item that no longer fit it.
pub(super) fn fit_moves(item: &mut Item) {
    let duration = item.duration;
    for module in item.animation.iter_mut().flat_map(|it| it.values_mut()) {
        module.duration = module.duration.min(duration);
    }
    if item.fade_in.unwrap_or(0.0) + item.fade_out.unwrap_or(0.0) > duration {
        item.fade_in = item.fade_in.map(|fade| fade.min(duration));
        let left = duration - item.fade_in.unwrap_or(0.0);
        item.fade_out = item.fade_out.map(|fade| fade.min(left));
        item.fade_out = item.fade_out.filter(|fade| *fade > 0.0);
    }
}

/// The item with a new end. What it plays is left to its caller.
pub(crate) fn ended_at(item: &Item, duration: Frame, fps: f64) -> Item {
    let whole = item.duration;
    let mut ended = Item {
        duration,
        ..item.clone()
    };
    ended.keys = ended
        .keys
        .map(|keys| box_keys_to(keys, duration, fps, whole));
    ended.gain_keys = ended.gain_keys.map(|keys| gain_keys_to(keys, duration));
    fit_moves(&mut ended);
    ended
}

/// The fields that `ended_at` changes, the length left out.
pub(crate) fn fields_ending_at(item: &Item, duration: Frame, fps: f64) -> Fields {
    let ended = ended_at(item, duration, fps);
    let number = |fields: Fields, key, was: Option<Frame>, now: Option<Frame>| {
        fields.when(was != now, |fields| {
            fields.positive(key, now.unwrap_or(0.0))
        })
    };
    let fields = number(Fields::new(), "fadeIn", item.fade_in, ended.fade_in);
    let fields = number(fields, "fadeOut", item.fade_out, ended.fade_out);
    fields
        .when(item.animation != ended.animation, |fields| {
            fields.value("animation", ended.animation.unwrap_or_default().to_value())
        })
        .when(item.keys != ended.keys, |fields| {
            fields.list_or_null("keys", ended.keys.unwrap_or_default().to_value())
        })
        .when(item.gain_keys != ended.gain_keys, |fields| {
            fields.list_or_null("gainKeys", ended.gain_keys.unwrap_or_default().to_value())
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use uncut_model::{JsonField as _, Op, Project};

    use crate::plan::Desk;
    use crate::sound::GainCurve;

    /// A picture of 100 frames, and under it a sound and a held clip that fade from 0 to -20 dB
    /// over 200 frames.
    fn film() -> Desk {
        let fade = json!([{ "frame": 0, "db": 0 }, { "frame": 200, "db": -20 }]);
        let video = |id: &str, frames: i64| json!({ "id": id, "kind": "video", "name": id, "path": format!("{id}.mp4"), "probe": { "frames": frames, "hasAudio": true } });
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [video("long", 900), video("short", 50)],
            "tracks": [
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                    { "id": "clip", "type": "clip", "media": "long", "in": 0, "duration": 100, "mute": true }
                ] },
                { "id": "music", "kind": "audio", "name": "Music", "items": [
                    { "id": "sound", "type": "audio", "media": "long", "in": 0, "start": 0, "duration": 200, "gainKeys": fade }
                ] },
            ],
        });
        Desk::new(Arc::new(Project::from_value(project).unwrap()))
    }

    fn end_level(desk: &Desk, ops: &[Op]) -> (f64, f64) {
        let after = Desk::new(desk.draft(ops).unwrap());
        let sound = after.find("sound").unwrap().item;
        let level = GainCurve::new(sound.gain_keys.as_deref()).at(sound.duration);
        let last = sound.gain_keys.iter().flatten().next_back().unwrap();
        assert_eq!(last.frame, sound.duration);
        (sound.duration, level)
    }

    #[test]
    fn whatever_shortens_a_sound_keeps_its_volume_at_the_new_end() {
        let desk = film();
        let fitted = desk.fit_to_video("sound").unwrap().plan.ops;
        assert_eq!(end_level(&desk, &fitted), (100.0, -10.0));
        let replaced = desk.replace_media("sound", "short").unwrap().ops;
        assert_eq!(end_level(&desk, &replaced), (50.0, -5.0));
        let faster = desk.set_speed("sound", 2.0, None).unwrap().plan.ops;
        assert_eq!(end_level(&desk, &faster), (100.0, -20.0));
    }
}
