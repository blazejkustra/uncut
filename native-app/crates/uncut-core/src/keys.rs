//! The keys of an item: values that change over its own frames.

use std::sync::LazyLock;

use uncut_maths::{Ease, FittedSpring, Key, KeyCurve, Pace, Spring};
use uncut_model::{Frame, KeyEase, Keyframe};

/// How far from its end a spring may be when its rest is left out.
const STILL: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyProperty {
    X,
    Y,
    Scale,
    Opacity,
    MaskX,
    MaskY,
    MaskW,
    MaskH,
}

impl KeyProperty {
    pub const ALL: [Self; 8] = [
        Self::X,
        Self::Y,
        Self::Scale,
        Self::Opacity,
        Self::MaskX,
        Self::MaskY,
        Self::MaskW,
        Self::MaskH,
    ];

    pub(crate) fn of(self, key: &Keyframe) -> Option<f64> {
        match self {
            Self::X => key.x,
            Self::Y => key.y,
            Self::Scale => key.scale,
            Self::Opacity => key.opacity,
            Self::MaskX => key.mask_x,
            Self::MaskY => key.mask_y,
            Self::MaskW => key.mask_w,
            Self::MaskH => key.mask_h,
        }
    }

    fn field(self, key: &mut Keyframe) -> &mut Option<f64> {
        match self {
            Self::X => &mut key.x,
            Self::Y => &mut key.y,
            Self::Scale => &mut key.scale,
            Self::Opacity => &mut key.opacity,
            Self::MaskX => &mut key.mask_x,
            Self::MaskY => &mut key.mask_y,
            Self::MaskW => &mut key.mask_w,
            Self::MaskH => &mut key.mask_h,
        }
    }

    pub(crate) fn set(self, key: &mut Keyframe, value: f64) {
        *self.field(key) = Some(value);
    }

    pub(crate) fn clear(self, key: &mut Keyframe) {
        *self.field(key) = None;
    }
}

/// The value of a property at a frame of the item. None when no key sets it.
pub fn value_at(
    keys: Option<&[Keyframe]>,
    property: KeyProperty,
    local: Frame,
    fps: f64,
) -> Option<f64> {
    Some(curve_of(keys?, property)?.at(local, fps))
}

/// How a property moves. None when no key sets it.
pub(crate) fn curve_of(keys: &[Keyframe], property: KeyProperty) -> Option<KeyCurve> {
    KeyCurve::new(keys.iter().filter_map(|key| {
        Some(Key {
            frame: key.frame,
            value: property.of(key)?,
            pace: pace_of(key.ease.unwrap_or(KeyEase::Linear)),
        })
    }))
}

fn pace_of(ease: KeyEase) -> Pace {
    match ease {
        KeyEase::Linear => Pace::Ease(Ease::Linear),
        KeyEase::In => Pace::Ease(Ease::In),
        KeyEase::Out => Pace::Ease(Ease::Out),
        KeyEase::InOut => Pace::Ease(Ease::InOut),
        KeyEase::Spring | KeyEase::SpringSettle => Pace::Spring(Spring::SETTLE),
        KeyEase::SpringSnap => Pace::Spring(Spring::SNAP),
        KeyEase::SpringLand => Pace::Spring(Spring::LAND),
        KeyEase::SpringBounce => Pace::Spring(Spring::BOUNCE),
    }
}

/// The seconds after which a key's spring is within a millionth of its end. None for a plain ease.
pub(crate) fn settle_seconds(ease: KeyEase) -> Option<f64> {
    static SNAP: LazyLock<f64> = LazyLock::new(|| Spring::SNAP.settle_time_within(STILL));
    static SETTLE: LazyLock<f64> = LazyLock::new(|| Spring::SETTLE.settle_time_within(STILL));
    static LAND: LazyLock<f64> = LazyLock::new(|| Spring::LAND.settle_time_within(STILL));
    static BOUNCE: LazyLock<f64> = LazyLock::new(|| Spring::BOUNCE.settle_time_within(STILL));
    match ease {
        KeyEase::Linear | KeyEase::In | KeyEase::Out | KeyEase::InOut => None,
        KeyEase::Spring | KeyEase::SpringSettle => Some(*SETTLE),
        KeyEase::SpringSnap => Some(*SNAP),
        KeyEase::SpringLand => Some(*LAND),
        KeyEase::SpringBounce => Some(*BOUNCE),
    }
}

/// How far a move is after `share` of its time. A spring is stretched to the move's length.
pub(crate) fn eased(ease: KeyEase, share: f64) -> f64 {
    static SNAP: LazyLock<FittedSpring> = LazyLock::new(|| FittedSpring::new(Spring::SNAP));
    static SETTLE: LazyLock<FittedSpring> = LazyLock::new(|| FittedSpring::new(Spring::SETTLE));
    static LAND: LazyLock<FittedSpring> = LazyLock::new(|| FittedSpring::new(Spring::LAND));
    static BOUNCE: LazyLock<FittedSpring> = LazyLock::new(|| FittedSpring::new(Spring::BOUNCE));
    match ease {
        KeyEase::Linear => Ease::Linear.at(share),
        KeyEase::In => Ease::In.at(share),
        KeyEase::Out => Ease::Out.at(share),
        KeyEase::InOut => Ease::InOut.at(share),
        KeyEase::Spring | KeyEase::SpringSettle => SETTLE.at(share),
        KeyEase::SpringSnap => SNAP.at(share),
        KeyEase::SpringLand => LAND.at(share),
        KeyEase::SpringBounce => BOUNCE.at(share),
    }
}
