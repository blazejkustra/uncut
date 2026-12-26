use std::f64::consts::{FRAC_PI_4, SQRT_2};

use uncut_compat::number::pow;
use uncut_model::{Frame, GainKey, Project, Track};

/// The end of a volume slider, −∞: nothing is heard from here down.
const SILENCE_DB: f64 = -60.0;

/// The factor a level in dB puts on a sound.
pub fn gain_of(db: f64) -> f64 {
    if db <= SILENCE_DB {
        0.0
    } else {
        pow(10.0, db / 20.0)
    }
}

/// How loud the sum of the tracks is played.
pub fn master_gain(project: &Project) -> f64 {
    let master = project.master.as_ref();
    gain_of(master.and_then(|master| master.gain_db).unwrap_or(0.0))
}

/// -1 (left) to 1 (right).
pub fn track_pan(track: &Track) -> f64 {
    let mixer = track.mixer.as_ref();
    let pan = mixer.and_then(|mixer| mixer.pan).unwrap_or(0.0);
    pan.clamp(-1.0, 1.0)
}

/// Left and right. The near side stays as loud as it is and the far one follows a curve of equal
/// power, so the middle changes nothing and no pan makes a sound clip.
pub fn pan_gains(pan: f64) -> [f64; 2] {
    let angle = (pan + 1.0) * FRAC_PI_4;
    if pan <= -1.0 {
        [1.0, 0.0]
    } else if pan >= 1.0 {
        [0.0, 1.0]
    } else if pan < 0.0 {
        [1.0, (SQRT_2 * libm::sin(angle)).min(1.0)]
    } else if pan > 0.0 {
        [(SQRT_2 * libm::cos(angle)).min(1.0), 1.0]
    } else {
        [1.0, 1.0]
    }
}

/// The volume keys of an item: dB over its frames, straight between two keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GainCurve(Vec<(Frame, f64)>);

impl GainCurve {
    pub fn new(keys: Option<&[GainKey]>) -> Self {
        let keys = keys.unwrap_or_default().iter();
        let mut points: Vec<_> = keys.map(|key| (key.frame, key.db)).collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self(points)
    }

    /// 0 without keys. It holds the first and the last key's level outside them.
    pub fn at(&self, local: Frame) -> f64 {
        let after = self.0.partition_point(|(frame, _)| *frame < local);
        let next = self.0.get(after);
        let previous = after.checked_sub(1).map(|before| &self.0[before]);
        match (previous, next) {
            (Some(from), Some(to)) => between(*from, *to, local),
            (Some((_, db)), None) | (None, Some((_, db))) => *db,
            (None, None) => 0.0,
        }
    }
}

/// The level at a frame on the straight line from one point to a later one.
pub(super) fn between(from: (Frame, f64), to: (Frame, f64), frame: Frame) -> f64 {
    from.1 + (to.1 - from.1) * (frame - from.0) / (to.0 - from.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pan_never_makes_a_side_louder() {
        assert_eq!(pan_gains(0.0), [1.0, 1.0]);
        assert_eq!(pan_gains(-1.0), [1.0, 0.0]);
        assert_eq!(pan_gains(1.0), [0.0, 1.0]);
        let [left, right] = pan_gains(0.5);
        assert!((20.0 * left.log10() + 5.33).abs() < 0.01);
        assert_eq!(right, 1.0);
        assert_eq!(pan_gains(-0.5)[0], 1.0);
    }

    #[test]
    fn the_lowest_level_is_silence() {
        assert_eq!(gain_of(-60.0), 0.0);
        assert!(gain_of(-59.99) > 0.0);
        assert_eq!(gain_of(0.0), 1.0);
    }

    #[test]
    fn a_volume_curve_holds_its_ends_and_steps_where_two_keys_share_a_frame() {
        let keys = [
            GainKey::new(20.0, -6.0),
            GainKey::new(10.0, 0.0),
            GainKey::new(20.0, -12.0),
        ];
        let curve = GainCurve::new(Some(&keys));
        let levels = [0.0, 15.0, 20.0, 21.0].map(|frame| curve.at(frame));
        assert_eq!(levels, [0.0, -3.0, -6.0, -12.0]);
        assert_eq!(GainCurve::new(None).at(5.0), 0.0);
    }
}
