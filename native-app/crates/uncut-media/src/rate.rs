use crate::time::MediaTime;

const SOUND_RATE: f64 = 48_000.0;
/// Absorbs the error of a frame number that was computed, so that it can't miss its sample.
const ROUNDING: f64 = 1e-6;

/// Pictures a second as a fraction: 30000/1001 for 29.97.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub num: u32,
    pub den: u32,
}

impl Rate {
    /// The exact fraction behind one of the eight project rates.
    pub fn of_project(fps: f64) -> Self {
        let whole = fps.round().clamp(1.0, 1000.0);
        let is_ntsc = (fps - whole * 1000.0 / 1001.0).abs() < 0.005;
        if is_ntsc {
            Self {
                num: whole as u32 * 1000,
                den: 1001,
            }
        } else {
            Self {
                num: (whole as u32).max(1),
                den: 1,
            }
        }
    }

    /// Any number of pictures a second, to a thousandth, and the NTSC rates exactly.
    pub fn of(fps: f64) -> Self {
        let project = Self::of_project(fps);
        if (project.per_second() - fps).abs() < 0.005 {
            return project;
        }
        Self {
            num: (fps.clamp(1.0, 1000.0) * 1000.0).round() as u32,
            den: 1000,
        }
    }

    pub fn per_second(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// How long one picture lasts.
    pub fn picture(self) -> MediaTime {
        MediaTime::new(self.den.into(), self.num)
    }

    /// The 48 kHz sample at which a project frame starts, rounded down.
    pub fn sample_of(self, frame: f64) -> u64 {
        let sample = frame * SOUND_RATE * f64::from(self.den) / f64::from(self.num);
        (sample + ROUNDING).floor().max(0.0) as u64
    }

    pub fn frame_of(self, sample: u64) -> f64 {
        sample as f64 * f64::from(self.num) / (SOUND_RATE * f64::from(self.den))
    }

    /// From a text like "30000/1001".
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (num, den) = text.split_once('/')?;
        let (num, den) = (num.parse().ok()?, den.parse().ok()?);
        (num > 0 && den > 0).then_some(Self { num, den })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eight_project_rates_are_exact() {
        let fraction = |fps| {
            let rate = Rate::of_project(fps);
            (rate.num, rate.den)
        };
        assert_eq!(fraction(23.976), (24_000, 1001));
        assert_eq!(fraction(29.97), (30_000, 1001));
        assert_eq!(fraction(59.94), (60_000, 1001));
        for fps in [24, 25, 30, 50, 60] {
            assert_eq!(fraction(f64::from(fps)), (fps, 1));
        }
    }

    #[test]
    fn a_rate_of_ones_own_keeps_its_fraction() {
        assert_eq!(Rate::of(12.5).per_second(), 12.5);
        assert_eq!(Rate::of(29.97), Rate::of_project(29.97));
        assert_eq!(Rate::of(24.0), Rate::of_project(24.0));
    }

    #[test]
    fn frames_and_samples_lead_to_each_other() {
        let rate = Rate::of_project(29.97);
        assert_eq!(rate.sample_of(1.0), 1601);
        assert_eq!(rate.sample_of(30_000.0), 48_048_000);
        for frame in [0.0, 1.0, 7.0, 1799.0, 107_892.0] {
            let sample = rate.sample_of(frame);
            assert!((rate.frame_of(sample) - frame).abs() < 0.001);
        }
        assert_eq!(Rate::of_project(30.0).sample_of(0.1 + 0.2 + 0.7), 1600);
    }
}
