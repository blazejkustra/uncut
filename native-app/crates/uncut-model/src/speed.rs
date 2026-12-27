//! Speed ramps: how many frames of its media a clip plays.

use uncut_maths::{Ease, mix};

use crate::project::{Item, ItemType, RampEase, SpeedKey};

/// Speed over a clip's own frames, held outside its keys.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeedCurve(Vec<Segment>);

#[derive(Clone, Debug, PartialEq)]
struct Segment {
    frame: f64,
    speed: f64,
    ease: Ease,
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
                ease: key.ease.unwrap_or(RampEase::Linear).into(),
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

    /// The clip's frame at which it has played this many media frames: the way back of
    /// `source_frames`.
    pub fn local_frame(&self, source_frames: f64) -> f64 {
        let played = source_frames + self.played_to(0.0);
        let (first, last) = (&self.0[0], &self.0[self.0.len() - 1]);
        if played <= first.played {
            return first.frame + played / first.speed;
        }
        if played >= last.played {
            return last.frame + (played - last.played) / last.speed;
        }
        let after = self.0.partition_point(|segment| segment.played < played);
        let (from, to) = (&self.0[after - 1], &self.0[after]);
        from.frame + share_at_area(from, to, played) * (to.frame - from.frame)
    }

    /// The slowest and the fastest speed of its keys.
    pub fn bounds(&self) -> (f64, f64) {
        let speeds = self.0.iter().map(|segment| segment.speed);
        speeds.fold((f64::INFINITY, 0.0), |(least, most), speed| {
            (least.min(speed), most.max(speed))
        })
    }

    pub fn speed_at(&self, local: f64) -> f64 {
        let after = self.0.partition_point(|segment| segment.frame <= local);
        let Some(before) = after.checked_sub(1) else {
            return self.0[0].speed;
        };
        let from = &self.0[before];
        self.0.get(after).map_or(from.speed, |to| {
            let share = (local - from.frame) / (to.frame - from.frame);
            mix(from.speed, to.speed, from.ease.at(share))
        })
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
    (to.frame - from.frame) * (from.speed * share + (to.speed - from.speed) * from.ease.area(share))
}

/// The share of the way from one key to the next at which `played` media frames have played.
fn share_at_area(from: &Segment, to: &Segment, played: f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..f64::MANTISSA_DIGITS - 1 {
        let middle = (low + high) / 2.0;
        if from.played + area(from, to, middle) < played {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}

impl From<RampEase> for Ease {
    fn from(ease: RampEase) -> Self {
        match ease {
            RampEase::Linear => Self::Linear,
            RampEase::In => Self::In,
            RampEase::Out => Self::Out,
            RampEase::InOut => Self::InOut,
        }
    }
}

impl Item {
    /// Whether it goes on past the end of its media, on the last picture or in silence.
    pub fn is_held(&self) -> bool {
        let can_hold = matches!(self.item_type, ItemType::Clip | ItemType::Audio);
        can_hold && self.hold == Some(true) && self.loops != Some(true)
    }

    pub fn is_reversed(&self) -> bool {
        self.reverse == Some(true)
    }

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

    /// The item's frame at which it has played this many media frames.
    pub fn local_frame(&self, source_frames: f64) -> f64 {
        match self.speed_curve() {
            Some(curve) => curve.local_frame(source_frames),
            None => source_frames / self.speed.unwrap_or(1.0),
        }
    }

    pub fn speed_at(&self, local: f64) -> f64 {
        match self.speed_curve() {
            Some(curve) => curve.speed_at(local),
            None => self.speed.unwrap_or(1.0),
        }
    }

    /// Media frames the whole item plays.
    pub fn source_span(&self) -> f64 {
        self.source_frames(self.duration)
    }
}
