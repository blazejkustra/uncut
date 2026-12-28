//! Zooms as the keys they are made of.

use uncut_model::{Frame, KeyEase, Keyframe};

use super::part::{View, hundredths, up};
use super::{Row, Zoom};
use crate::keys::KeyProperty;
use crate::plan::box_keys::says_something;

/// The picture has to grow by this much for a zoom.
const LEAST_GROWTH: f64 = 1.02;
const PLACE: [KeyProperty; 3] = [KeyProperty::X, KeyProperty::Y, KeyProperty::Scale];

/// The frames of the keys that move or scale a clip, in order.
pub(super) fn place_frames(keys: &[Keyframe]) -> Vec<Frame> {
    let is_place = |key: &&Keyframe| PLACE.iter().any(|it| it.of(key).is_some());
    let mut frames: Vec<_> = keys.iter().filter(is_place).map(|key| key.frame).collect();
    frames.sort_by(f64::total_cmp);
    frames.dedup();
    frames
}

/// The clip stays where it is from one frame to another.
struct Stay {
    from: Frame,
    until: Frame,
    view: View,
}

fn stays(frames: &[Frame], duration: Frame, look: impl Fn(Frame) -> View) -> Vec<Stay> {
    let mut stays: Vec<Stay> = Vec::new();
    for frame in frames {
        let view = look(*frame);
        match stays.last_mut().filter(|stay| stay.view.is_like(&view)) {
            Some(stay) => stay.until = *frame,
            None => stays.push(Stay {
                from: *frame,
                until: *frame,
                view,
            }),
        }
    }
    if let Some(first) = stays.first_mut() {
        first.from = first.from.min(0.0);
    }
    if let Some(last) = stays.last_mut() {
        last.until = duration.max(last.until);
    }
    stays
}

/// `own` is the scale of the clip without keys.
pub(super) fn zooms_in(
    keys: &[Keyframe],
    row: &Row,
    own: f64,
    look: impl Fn(Frame) -> View,
) -> Vec<Zoom> {
    let stays = stays(&place_frames(keys), row.duration, look);
    let base = stays.iter().map(|stay| stay.view.scale).fold(own, f64::min);
    let is_zoom =
        |stay: &Stay| stay.view.scale > base * LEAST_GROWTH && stay.until - stay.from >= row.least;
    let ease_at = |frame: Frame| {
        let mut keys = keys.iter().rev();
        let key = keys.find(|key| key.frame == frame && KeyProperty::Scale.of(key).is_some());
        key.and_then(|key| key.ease).unwrap_or(KeyEase::Linear)
    };
    let zoom_of = |(index, stay): (usize, &Stay)| {
        let before = index.checked_sub(1).map(|index| &stays[index]);
        let after = stays.get(index + 1);
        let to = after.map_or(stay.until, |after| after.from);
        let is_touching = after.is_some_and(is_zoom);
        Zoom {
            from: before.map_or(stay.from, |before| before.until),
            held: stay.from,
            until: stay.until,
            to,
            view: stay.view,
            growth: stay.view.scale / base,
            is_touching,
            into: before.map_or(KeyEase::InOut, |before| ease_at(before.until)),
            out: after.map_or(KeyEase::InOut, |_| ease_at(stay.until)),
            leaves: match is_touching || to == stay.until {
                true => row.moving,
                false => to - stay.until,
            },
        }
    };
    let zooms = stays.iter().enumerate().filter(|(_, stay)| is_zoom(stay));
    zooms.map(zoom_of).collect()
}

/// Where the clip is when it doesn't zoom, by the keys of its zooms. None when they never leave.
pub(super) fn rest_of(
    keys: &[Keyframe],
    zooms: &[Zoom],
    look: impl Fn(Frame) -> View,
) -> Option<View> {
    let is_held = |frame: Frame| {
        zooms
            .iter()
            .any(|zoom| zoom.held <= frame && frame <= zoom.until)
    };
    let frames = place_frames(keys).into_iter();
    frames.filter(|frame| !is_held(*frame)).map(look).next()
}

/// The keys without those that make these zooms.
pub(super) fn without<'a>(
    keys: &[Keyframe],
    zooms: impl IntoIterator<Item = &'a Zoom>,
) -> Vec<Keyframe> {
    let mut keys = keys.to_vec();
    for zoom in zooms {
        let inside = |key: &&mut Keyframe| zoom.from <= key.frame && key.frame <= zoom.to;
        for key in keys.iter_mut().filter(inside) {
            PLACE.iter().for_each(|property| property.clear(key));
        }
    }
    keys.retain(says_something);
    keys
}

/// The keys with other zooms than before.
pub(super) fn with_zooms(
    keys: &[Keyframe],
    before: &[Zoom],
    after: &[Zoom],
    rest_at: impl Fn(Frame) -> View,
) -> Vec<Keyframe> {
    let gone = before.iter().filter(|zoom| !after.contains(zoom));
    let new = after.iter().filter(|zoom| !before.contains(zoom));
    let mut keys = without(keys, gone.chain(new));
    let mut from_zoom: Option<&Zoom> = None;
    for zoom in after {
        if zoom.from < zoom.held {
            let start = from_zoom.map_or_else(|| rest_at(zoom.from), |before| before.view);
            put(&mut keys, zoom.from, start, Some(zoom.into));
        }
        put(&mut keys, zoom.held, zoom.view, None);
        if zoom.until < zoom.to {
            put(&mut keys, zoom.until, zoom.view, Some(zoom.out));
        }
        if zoom.until < zoom.to && !zoom.is_touching {
            put(&mut keys, zoom.to, rest_at(zoom.to), None);
        }
        from_zoom = zoom.is_touching.then_some(zoom);
    }
    keys.sort_by(|one, other| one.frame.total_cmp(&other.frame));
    keys
}

fn put(keys: &mut Vec<Keyframe>, frame: Frame, view: View, ease: Option<KeyEase>) {
    let index = match keys.iter().rposition(|key| key.frame == frame) {
        Some(index) => index,
        None => {
            keys.push(Keyframe::new(frame));
            keys.len() - 1
        }
    };
    let key = &mut keys[index];
    let before = key.clone();
    KeyProperty::X.set(key, hundredths(view.x));
    KeyProperty::Y.set(key, hundredths(view.y));
    KeyProperty::Scale.set(key, up(view.scale));
    if let Some(ease) = ease {
        key.ease = Some(ease).filter(|ease| *ease != KeyEase::Linear);
    }
    key.put_new_keys_last(&before);
}
