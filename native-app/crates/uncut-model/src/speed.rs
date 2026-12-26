//! Speed ramps: how many frames of its media a clip plays.

use uncut_compat::number::pow;

use crate::project::{Item, RampEase, SpeedKey};

/// Speed over a clip's own frames, held outside its keys.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeedCurve(Vec<Segment>);

#[derive(Clone, Debug, PartialEq)]
struct Segment {
    frame: f64,
    speed: f64,
    ease: RampEase,
    /// Media frames from the first key to this one.
    played: f64,
}

impl SpeedCurve {
    /// None without a usable key. Of two keys on one frame the later one counts.
    pub fn new(keys: &[SpeedKey]) -> Option<Self> {
        let mut segments: Vec<Segment> = Vec::new();
        for key in usable_keys(keys) {
            let next = Segment {
                frame: key.frame,
                speed: key.speed,
                ease: key.ease.unwrap_or(RampEase::Linear),
                played: 0.0,
            };
            let played = segments
                .last()
                .map_or(0.0, |last| last.played + area(last, &next, 1.0));
            segments.push(Segment { played, ..next });
        }
        (!segments.is_empty()).then_some(Self(segments))
    }

    /// Media frames played in the clip's first `local` frames.
    pub fn source_frames(&self, local: f64) -> f64 {
        self.played_to(local) - self.played_to(0.0)
    }

    fn played_to(&self, local: f64) -> f64 {
        let after = self.0.partition_point(|segment| segment.frame <= local);
        let Some(before) = after.checked_sub(1) else {
            let first = &self.0[0];
            return (local - first.frame) * first.speed;
        };
        let from = &self.0[before];
        match self.0.get(after) {
            None => from.played + (local - from.frame) * from.speed,
            Some(to) => {
                let share = (local - from.frame) / (to.frame - from.frame);
                from.played + area(from, to, share)
            }
        }
    }
}

fn usable_keys(keys: &[SpeedKey]) -> Vec<&SpeedKey> {
    let mut sorted: Vec<_> = keys.iter().collect();
    sorted.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let mut usable: Vec<&SpeedKey> = Vec::new();
    for key in sorted {
        if !key.frame.is_finite() || !key.speed.is_finite() || key.speed <= 0.0 {
            continue;
        }
        if usable.last().is_some_and(|last| last.frame == key.frame) {
            usable.pop();
        }
        usable.push(key);
    }
    usable
}

/// Media frames played from one key to `share` (0 to 1) of the way to the next.
fn area(from: &Segment, to: &Segment, share: f64) -> f64 {
    (to.frame - from.frame)
        * (from.speed * share + (to.speed - from.speed) * eased_area(from.ease, share))
}

/// The integral of an ease from 0 to `share`.
fn eased_area(ease: RampEase, share: f64) -> f64 {
    match ease {
        RampEase::Linear => pow(share, 2.0) / 2.0,
        RampEase::In => pow(share, 4.0) / 4.0,
        RampEase::Out => share - (1.0 - pow(1.0 - share, 4.0)) / 4.0,
        RampEase::InOut if share < 0.5 => pow(share, 4.0),
        RampEase::InOut => share - 0.5 + pow(2.0 - 2.0 * share, 4.0) / 16.0,
    }
}

impl Item {
    pub fn speed_curve(&self) -> Option<SpeedCurve> {
        self.speed_keys.as_deref().and_then(SpeedCurve::new)
    }

    /// Media frames the item plays in its first `local` frames.
    pub fn source_frames(&self, local: f64) -> f64 {
        match self.speed_curve() {
            Some(curve) => curve.source_frames(local),
            None => local * self.speed.unwrap_or(1.0),
        }
    }

    /// Media frames the whole item plays.
    pub fn source_span(&self) -> f64 {
        self.source_frames(self.duration)
    }
}
