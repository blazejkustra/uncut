//! The keys of an item: values that change over its own frames.

use std::sync::LazyLock;

use uncut_maths::{Ease, FittedSpring, Key, KeyCurve, Pace, Spring};
use uncut_model::{Frame, KeyEase, Keyframe};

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
    fn of(self, key: &Keyframe) -> Option<f64> {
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
}

/// The value of a property at a frame of the item. None when no key sets it.
pub fn value_at(
    keys: Option<&[Keyframe]>,
    property: KeyProperty,
    local: Frame,
    fps: f64,
) -> Option<f64> {
    let keys = keys?.iter().filter_map(|key| {
        Some(Key {
            frame: key.frame,
            value: property.of(key)?,
            pace: pace_of(key.ease.unwrap_or(KeyEase::Linear)),
        })
    });
    Some(KeyCurve::new(keys)?.at(local, fps))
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
