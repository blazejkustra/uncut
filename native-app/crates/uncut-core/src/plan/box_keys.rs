use uncut_compat::number::{round, to_fixed};
use uncut_model::{Frame, Id, Item, ItemType, JsonField, KeyEase, Keyframe, MediaKind, Transform};

use super::desk::{Desk, Spot};
use super::fields::Fields;
use super::{Plan, Planned};
use crate::clip_box::{ClipBox, Size};
use crate::component::component_box;
use crate::effects::{ClipMask, mask_of};
use crate::keys::KeyProperty;

const CLIP_GONE: &str = "That clip isn't in the project any more.";

/// The properties whose keys show as diamonds on an item. Those of a mask don't.
const SHOWN: [KeyProperty; 4] = [
    KeyProperty::X,
    KeyProperty::Y,
    KeyProperty::Scale,
    KeyProperty::Opacity,
];

/// What the keys of a property say about a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyState {
    /// One is there.
    On,
    /// They are elsewhere.
    Keyed,
    None,
}

impl KeyState {
    pub fn of(item: &Item, property: KeyProperty, local: Frame) -> Self {
        let keys = item.keys.iter().flatten();
        let mut keyed = keys.filter(|key| property.of(key).is_some()).peekable();
        if keyed.peek().is_none() {
            Self::None
        } else if keyed.any(|key| key.frame == local) {
            Self::On
        } else {
            Self::Keyed
        }
    }
}

fn is_shown(key: &Keyframe) -> bool {
    SHOWN.iter().any(|property| property.of(key).is_some())
}

/// The frames of an item that have a diamond, in order.
pub fn key_frames(item: &Item) -> Vec<Frame> {
    let keys = item.keys.iter().flatten().filter(|key| is_shown(key));
    let mut frames: Vec<_> = keys.map(|key| key.frame).collect();
    frames.sort_by(f64::total_cmp);
    frames.dedup();
    frames
}

/// How the item moves on from its key at a frame. A spring counts as linear here, as it isn't one
/// of the eases on offer.
pub fn key_ease(item: &Item, local: Frame) -> Option<KeyEase> {
    let keys = item.keys.iter().flatten();
    let key = keys.rev().find(|key| key.frame == local && is_shown(key))?;
    let ease = key.ease.filter(|ease| ease_name(*ease).is_some());
    Some(ease.unwrap_or(KeyEase::Linear))
}

fn ease_name(ease: KeyEase) -> Option<&'static str> {
    match ease {
        KeyEase::Linear => Some("linear"),
        KeyEase::In => Some("ease in"),
        KeyEase::Out => Some("ease out"),
        KeyEase::InOut => Some("ease in-out"),
        _ => None,
    }
}

pub fn property_name(property: KeyProperty) -> &'static str {
    match property {
        KeyProperty::X => "X",
        KeyProperty::Y => "Y",
        KeyProperty::Scale => "scale",
        KeyProperty::Opacity => "opacity",
        KeyProperty::MaskX => "mask X",
        KeyProperty::MaskY => "mask Y",
        KeyProperty::MaskW => "mask width",
        KeyProperty::MaskH => "mask height",
    }
}

/// The keys with a property set at a frame: on the key there, else on a new one.
fn with_key(item: &Item, property: KeyProperty, frame: Frame, value: f64) -> Vec<Keyframe> {
    let mut keys = item.keys.clone().unwrap_or_default();
    match keys.iter_mut().rev().find(|key| key.frame == frame) {
        Some(key) => {
            let before = key.clone();
            property.set(key, value);
            key.put_new_keys_last(&before);
        }
        None => {
            let mut key = Keyframe::new(frame);
            property.set(&mut key, value);
            keys.push(key);
        }
    }
    keys.sort_by(|one, other| one.frame.total_cmp(&other.frame));
    keys
}

/// The keys without a property at a frame, and without those that this leaves empty.
fn without_key(item: &Item, property: KeyProperty, frame: Frame) -> Vec<Keyframe> {
    let mut keys = item.keys.clone().unwrap_or_default();
    for key in keys.iter_mut().filter(|key| key.frame == frame) {
        property.clear(key);
    }
    keys.retain(says_something);
    keys
}

/// Whether a key keeps any property.
pub(super) fn says_something(key: &Keyframe) -> bool {
    let mut properties = KeyProperty::ALL.iter();
    properties.any(|property| property.of(key).is_some())
}

/// Sets the keys of an item, or removes the field when there are none.
pub(crate) fn set_keys(fields: Fields, keys: &[Keyframe]) -> Fields {
    if keys.is_empty() {
        fields.null("keys")
    } else {
        fields.value("keys", keys.to_vec().to_value())
    }
}

impl Desk {
    /// The box of a clip or a drawn component at one of its frames.
    pub(super) fn box_at(&self, item: &Item, local: Frame) -> Option<ClipBox> {
        let canvas = &self.project().canvas;
        if item.item_type != ItemType::Clip {
            return component_box(item, canvas, local);
        }
        let media = self.media_of(item);
        let media = media.filter(|media| media.kind != MediaKind::Audio)?;
        let transform = item.transform.clone().unwrap_or(Transform::new());
        let picture = Size::of_media(media);
        Some(ClipBox::at(
            &transform,
            item.keys.as_deref(),
            canvas,
            picture,
            local,
        ))
    }

    /// The value of a property at a frame of an item with its box there, as a key keeps it.
    fn key_value(&self, item: &Item, shown: &ClipBox, property: KeyProperty, local: Frame) -> f64 {
        let hundredths = |value: f64| round(value * 100.0) / 100.0;
        let own = shown.own();
        let area = Size {
            width: own.w,
            height: own.h,
        };
        let mask = mask_of(item);
        let mask = mask.map(|mask| mask.at(item.keys.as_deref(), local, area, self.fps()));
        let of_mask = |read: fn(&ClipMask) -> f64| {
            let mask = mask.as_ref().map(|mask| round(read(mask)));
            mask.unwrap_or_else(|| hundredths(shown.opacity))
        };
        match property {
            KeyProperty::X => round(own.x),
            KeyProperty::Y => round(own.y),
            KeyProperty::Scale => hundredths(shown.scale),
            KeyProperty::Opacity => hundredths(shown.opacity),
            KeyProperty::MaskX => of_mask(|mask| mask.x),
            KeyProperty::MaskY => of_mask(|mask| mask.y),
            KeyProperty::MaskW => of_mask(|mask| mask.w),
            KeyProperty::MaskH => of_mask(|mask| mask.h),
        }
    }

    /// Adds a key with the value a property has at the playhead, or removes the one there.
    pub fn toggle_key(&self, item: &str, property: KeyProperty, frame: Frame) -> Planned {
        let spot = self.find(item).ok_or(CLIP_GONE)?;
        let local = round(frame - spot.start);
        let nearest = local.max(0.0).min(spot.item.duration - 1.0);
        let shown = self.box_at(spot.item, nearest).ok_or(CLIP_GONE)?;
        if local != nearest {
            return Err("Move the playhead over the clip to add a key.".to_owned());
        }
        let name = property_name(property);
        let at = to_fixed(local / self.fps(), 1);
        let is_on = KeyState::of(spot.item, property, local) == KeyState::On;
        let (keys, summary) = if is_on {
            let keys = without_key(spot.item, property, local);
            (keys, format!("Remove {name} key at {at} s"))
        } else {
            let value = self.key_value(spot.item, &shown, property, local);
            let keys = with_key(spot.item, property, local, value);
            (keys, format!("Add {name} key at {at} s"))
        };
        self.update(item, set_keys(Fields::new(), &keys), summary)
    }

    /// Sets how an item moves on from its key at a frame of its own to the next one.
    pub fn set_key_ease(&self, item: &str, local: Frame, ease: KeyEase) -> Planned {
        let spot = self.find(item).ok_or(CLIP_GONE)?;
        let mut keys = spot.item.keys.clone().unwrap_or_default();
        if !keys.iter().any(|key| key.frame == local) {
            return Err("Move the playhead onto a key to set its ease.".to_owned());
        }
        if key_ease(spot.item, local) == Some(ease) {
            return Ok(Plan::default());
        }
        for key in keys.iter_mut().filter(|key| key.frame == local) {
            key.ease = None;
            let before = key.clone();
            key.ease = Some(ease).filter(|ease| *ease != KeyEase::Linear);
            key.put_new_keys_last(&before);
        }
        let name = ease_name(ease).unwrap_or(ease.as_str());
        let at = to_fixed(local / self.fps(), 1);
        self.update(
            item,
            Fields::new().value("keys", keys.to_value()),
            format!("Set the key at {at} s to {name}"),
        )
    }

    /// The project frames of the keys of these items, or of all items when there are none.
    fn keys_around(&self, items: &[Id]) -> Vec<Frame> {
        let spots: Vec<_> = if items.is_empty() {
            self.spots().collect()
        } else {
            self.find_all(items)
        };
        let on = |spot: Spot| {
            let frames = key_frames(spot.item).into_iter();
            frames.map(move |frame| spot.start + frame)
        };
        spots.into_iter().flat_map(on).collect()
    }

    pub fn next_key(&self, frame: Frame, items: &[Id]) -> Option<Frame> {
        let frame = round(frame);
        let keys = self.keys_around(items).into_iter();
        keys.filter(|key| *key > frame).min_by(f64::total_cmp)
    }

    pub fn previous_key(&self, frame: Frame, items: &[Id]) -> Option<Frame> {
        let frame = round(frame);
        let keys = self.keys_around(items).into_iter();
        keys.filter(|key| *key < frame).max_by(f64::total_cmp)
    }

    /// Starts the media of a clip over when the clip is longer, or not.
    pub fn set_loop(&self, item: &str, on: bool) -> Planned {
        let spot = self.find(item).ok_or(CLIP_GONE)?;
        let summary = if on { "Loop clip" } else { "Stop looping clip" };
        self.switch_field(item, "loop", spot.item.loops, on, summary)
    }

    /// Holds the last frame of the media of a clip when the clip is longer, or not.
    pub fn set_hold(&self, item: &str, on: bool) -> Planned {
        let spot = self.find(item).ok_or(CLIP_GONE)?;
        let summary = if on {
            "Hold the last frame"
        } else {
            "Stop holding the last frame"
        };
        self.switch_field(item, "hold", spot.item.hold, on, summary)
    }

    pub(super) fn switch_field(
        &self,
        item: &str,
        key: &str,
        was: Option<bool>,
        on: bool,
        summary: &str,
    ) -> Planned {
        if (was == Some(true)) == on {
            return Ok(Plan::default());
        }
        let set = if on {
            Fields::new().flag(key, true)
        } else {
            Fields::new().null(key)
        };
        self.update(item, set, summary.to_owned())
    }
}
