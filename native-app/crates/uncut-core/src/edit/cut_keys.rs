use uncut_compat::number::round;
use uncut_maths::{Ease, KeyCurve, Pace};
use uncut_model::{Frame, KeyEase, Keyframe};

use crate::keys::{KeyProperty, curve_of, settle_seconds};

/// The rate springs run at when nobody gives one. The values at a cut are always taken at it, as
/// in the TypeScript app.
const DEFAULT_FPS: f64 = 30.0;

/// Values on keys are kept to a millionth.
const PRECISION: f64 = 1e6;

fn rounded(value: f64) -> f64 {
    round(value * PRECISION) / PRECISION
}

/// Box keys ready to be parted at a frame: every keyed property has its value there on a key. A
/// move that is cut through and isn't straight gets a key on each of its frames, because no ease
/// describes a part of another. `limit` is the last frame of the item.
pub(crate) fn with_cut_key(keys: &[Keyframe], at: Frame, fps: f64, limit: Frame) -> Vec<Keyframe> {
    let mut keys = with_baked_springs(keys, at, fps, limit);
    let mut added: Vec<(Frame, KeyProperty, f64)> = Vec::new();
    for property in KeyProperty::ALL {
        let Some(curve) = curve_of(&keys, property) else {
            continue;
        };
        for frame in frames_to_key(&curve, at) {
            added.push((frame, property, rounded(curve.at(frame, DEFAULT_FPS))));
        }
    }
    if added.is_empty() {
        return keys;
    }
    added.sort_by(|a, b| a.0.total_cmp(&b.0));
    let own = keys.len();
    for values in added.chunk_by(|a, b| a.0 == b.0) {
        let frame = values[0].0;
        let place = keys[..own].iter().rposition(|key| key.frame == frame);
        let place = place.unwrap_or_else(|| {
            keys.push(Keyframe::new(frame));
            keys.len() - 1
        });
        let before = keys[place].clone();
        for (_, property, value) in values {
            property.set(&mut keys[place], *value);
        }
        keys[place].put_new_keys_last(&before);
    }
    keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    keys
}

/// The keys of an item whose frames [from, to) are taken out. The frames beside the cut keep their
/// values, and the keys after it move earlier. `duration` is the length before the cut.
pub(crate) fn keys_without(
    keys: &[Keyframe],
    (from, to): (Frame, Frame),
    fps: f64,
    duration: Frame,
) -> Vec<Keyframe> {
    let mut keys = keys.to_vec();
    if to < duration {
        keys = with_cut_key(&keys, to, fps, duration);
    }
    if from > 0.0 {
        keys = with_cut_key(&keys, from - 1.0, fps, duration);
    }
    keys.retain(|key| key.frame < from || key.frame >= to);
    for key in keys.iter_mut().filter(|key| key.frame >= to) {
        key.frame -= to - from;
    }
    keys
}

/// The frames of a property that need a key before a cut.
fn frames_to_key(curve: &KeyCurve, at: Frame) -> Vec<Frame> {
    let keys = curve.keys();
    let after = keys.partition_point(|key| key.frame < at);
    if keys.get(after).is_some_and(|key| key.frame == at) {
        return Vec::new();
    }
    let mut frames = vec![at];
    let from = after.checked_sub(1).map(|before| keys[before]);
    if let Some((from, to)) = from.zip(keys.get(after))
        && from.pace != Pace::Ease(Ease::Linear)
    {
        let mut frame = from.frame + 1.0;
        while frame < to.frame {
            frames.push(frame);
            frame += 1.0;
        }
    }
    frames
}

/// Keys with springs, as straight keys on every frame until the last spring rests, when the cut
/// falls into that stretch: a spring runs on past the next key, so no part of it stands alone.
fn with_baked_springs(keys: &[Keyframe], at: Frame, fps: f64, limit: Frame) -> Vec<Keyframe> {
    let springs = keys.iter().filter_map(|key| settle_seconds(key.ease?));
    let Some(settle) = springs.reduce(f64::max) else {
        return keys.to_vec();
    };
    let fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        DEFAULT_FPS
    };
    let frames = keys.iter().map(|key| key.frame);
    let first = frames.clone().fold(f64::INFINITY, f64::min);
    let last = frames.fold(f64::NEG_INFINITY, f64::max);
    let end = f64::min(last + (settle * fps).ceil(), limit.max(last));
    if at <= first || at >= end {
        return keys.to_vec();
    }
    let curves: Vec<_> = KeyProperty::ALL
        .into_iter()
        .filter_map(|property| Some((property, curve_of(keys, property)?)))
        .collect();
    let mut baked = Vec::new();
    let mut frame = first;
    while frame <= end {
        let own = keys.iter().rfind(|key| key.frame == frame).cloned();
        let own = own.unwrap_or_else(|| Keyframe::new(frame));
        let mut key = own.clone();
        for (property, curve) in &curves {
            property.set(&mut key, rounded(curve.at(frame, fps)));
        }
        key.put_new_keys_last(&own);
        let without_ease = key.clone();
        key.ease = Some(KeyEase::Linear);
        key.put_new_keys_last(&without_ease);
        baked.push(key);
        frame += 1.0;
    }
    baked
}
