use std::sync::Arc;

use uncut_model::speed::SpeedCurve;

/// How far into its media an item gets as it plays. Both are in samples at 48 kHz from where it
/// begins.
#[derive(Clone, Debug, PartialEq)]
pub enum Pace {
    Steady(f64),
    Ramp(Arc<RampedPace>),
}

#[derive(Debug, PartialEq)]
pub struct RampedPace {
    curve: SpeedCurve,
    samples_per_frame: f64,
    /// The item's frame at which it begins to be heard.
    from: f64,
    played_before: f64,
    times: f64,
}

impl Pace {
    pub fn ramp(curve: SpeedCurve, from: f64, samples_per_frame: f64) -> Self {
        Self::Ramp(Arc::new(RampedPace {
            played_before: curve.source_frames(from),
            curve,
            samples_per_frame,
            from,
            times: 1.0,
        }))
    }

    /// The same one, `times` as fast.
    pub fn times(&self, times: f64) -> Self {
        match self {
            Self::Steady(speed) => Self::Steady(speed * times),
            Self::Ramp(ramp) => Self::Ramp(Arc::new(RampedPace {
                curve: ramp.curve.clone(),
                times: ramp.times * times,
                ..**ramp
            })),
        }
    }

    pub fn at(&self, sample: f64) -> f64 {
        match self {
            Self::Steady(speed) => sample * speed,
            Self::Ramp(ramp) => {
                let played = ramp.curve.source_frames(ramp.frame(sample)) - ramp.played_before;
                played * ramp.samples_per_frame * ramp.times
            }
        }
    }

    pub fn speed_at(&self, sample: f64) -> f64 {
        match self {
            Self::Steady(speed) => *speed,
            Self::Ramp(ramp) => ramp.curve.speed_at(ramp.frame(sample)) * ramp.times,
        }
    }

    pub fn slowest(&self) -> f64 {
        self.bounds().0
    }

    pub fn fastest(&self) -> f64 {
        self.bounds().1
    }

    fn bounds(&self) -> (f64, f64) {
        match self {
            Self::Steady(speed) => (*speed, *speed),
            Self::Ramp(ramp) => {
                let (slowest, fastest) = ramp.curve.bounds();
                (slowest * ramp.times, fastest * ramp.times)
            }
        }
    }
}

impl RampedPace {
    fn frame(&self, sample: f64) -> f64 {
        self.from + sample / self.samples_per_frame
    }
}
