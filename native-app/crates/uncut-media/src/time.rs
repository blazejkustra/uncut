use std::cmp::Ordering;
use std::fmt;

const NANOSECONDS: u32 = 1_000_000_000;

/// An exact time in a media file, in seconds as a fraction.
#[derive(Clone, Copy)]
pub struct MediaTime {
    ticks: i64,
    scale: u32,
}

impl MediaTime {
    pub const ZERO: Self = Self { ticks: 0, scale: 1 };

    pub(crate) const EARLIEST: Self = Self {
        ticks: i64::MIN,
        scale: 1,
    };

    /// Later than anything in a file.
    pub const FOREVER: Self = Self {
        ticks: i64::MAX,
        scale: 1,
    };

    /// How much later than asked a frame may start and still be the one shown (D38, D55): times
    /// that went through decimals must not fall just short of their frame.
    pub const TOLERANCE: Self = Self {
        ticks: 1,
        scale: 10_000,
    };

    /// `ticks` of `1 / scale` seconds. A scale of 0 counts as 1.
    pub const fn new(ticks: i64, scale: u32) -> Self {
        Self {
            ticks,
            scale: if scale == 0 { 1 } else { scale },
        }
    }

    /// The nearest nanosecond. Not a number gives zero.
    pub fn from_seconds(seconds: f64) -> Self {
        Self::new(
            (seconds * f64::from(NANOSECONDS)).round() as i64,
            NANOSECONDS,
        )
    }

    pub fn seconds(self) -> f64 {
        self.ticks as f64 / f64::from(self.scale)
    }

    pub fn ticks(self) -> i64 {
        self.ticks
    }

    pub fn scale(self) -> u32 {
        self.scale
    }

    pub fn plus(self, other: Self) -> Self {
        let scale = lcm(self.scale, other.scale);
        let ticks = self.at_scale(scale) + other.at_scale(scale);
        Self::fitted(ticks, scale)
    }

    pub fn minus(self, other: Self) -> Self {
        self.plus(Self {
            ticks: other.ticks.saturating_neg(),
            scale: other.scale,
        })
    }

    fn at_scale(self, scale: u64) -> i128 {
        i128::from(self.ticks) * i128::from(scale / u64::from(self.scale))
    }

    fn fitted(ticks: i128, scale: u64) -> Self {
        let common = gcd_wide(ticks.unsigned_abs(), u128::from(scale)).max(1);
        let (ticks, scale) = (ticks / common as i128, u128::from(scale) / common);
        match (i64::try_from(ticks), u32::try_from(scale)) {
            (Ok(ticks), Ok(scale)) => Self { ticks, scale },
            _ => Self::from_seconds(ticks as f64 / scale as f64),
        }
    }
}

impl PartialEq for MediaTime {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for MediaTime {}

impl PartialOrd for MediaTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for MediaTime {
    fn cmp(&self, other: &Self) -> Ordering {
        let left = i128::from(self.ticks) * i128::from(other.scale);
        let right = i128::from(other.ticks) * i128::from(self.scale);
        left.cmp(&right)
    }
}

impl fmt::Debug for MediaTime {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}/{}", self.ticks, self.scale)
    }
}

pub(crate) fn gcd(a: u64, b: u64) -> u64 {
    gcd_wide(u128::from(a), u128::from(b)) as u64
}

fn gcd_wide(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

pub(crate) fn lcm(a: u32, b: u32) -> u64 {
    let (a, b) = (u64::from(a), u64::from(b));
    a / gcd(a, b).max(1) * b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_of_different_scales_compare_and_add_exactly() {
        let ntsc = MediaTime::new(1001, 30_000);
        assert_eq!(ntsc, MediaTime::new(2002, 60_000));
        assert!(ntsc > MediaTime::new(1, 30));
        assert_eq!(
            ntsc.plus(MediaTime::new(1, 2)),
            MediaTime::new(16_001, 30_000)
        );
        assert_eq!(ntsc.minus(ntsc), MediaTime::ZERO);
    }

    #[test]
    fn extreme_times_never_overflow() {
        let far = MediaTime::new(i64::MAX, 3);
        let sum = far.plus(MediaTime::new(i64::MAX, u32::MAX));
        assert!(sum > MediaTime::ZERO);
        assert!(MediaTime::new(i64::MIN, 7).minus(far) < MediaTime::ZERO);
        assert_eq!(MediaTime::from_seconds(f64::NAN), MediaTime::ZERO);
    }
}
