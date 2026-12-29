/// A damped spring that pulls a value from 0 to 1. It is a closed form of time, so a frame looks the
/// same whatever was asked before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
    /// At the start, in distances per second.
    pub velocity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringState {
    pub value: f64,
    pub velocity: f64,
}

/// How far from its end a spring may be and still count as settled.
const SETTLED: f64 = 1e-3;
const LONGEST_SETTLE: f64 = 120.0;
const CRITICAL: f64 = 1e-6;

impl Spring {
    /// Stiff, with no overshoot to see.
    pub const SNAP: Self = Self::at_rest(400.0, 36.0);
    /// Soft, about 2 % over.
    pub const SETTLE: Self = Self::at_rest(170.0, 20.0);
    /// One overshoot of about 11 %.
    pub const LAND: Self = Self::at_rest(220.0, 17.0);
    /// A few swings, the first about 43 % over.
    pub const BOUNCE: Self = Self::at_rest(300.0, 9.0);

    pub const fn at_rest(stiffness: f64, damping: f64) -> Self {
        Self {
            stiffness,
            damping,
            mass: 1.0,
            velocity: 0.0,
        }
    }

    fn natural_frequency(&self) -> f64 {
        libm::sqrt(self.stiffness / self.mass)
    }

    /// Under 1 it swings past its end, over 1 it creeps in.
    fn damping_ratio(&self) -> f64 {
        self.damping / (2.0 * libm::sqrt(self.stiffness * self.mass))
    }

    pub fn value_at(&self, seconds: f64) -> f64 {
        self.state_at(seconds).value
    }

    pub fn state_at(&self, seconds: f64) -> SpringState {
        if seconds <= 0.0 {
            return SpringState {
                value: 0.0,
                velocity: self.velocity,
            };
        }
        let ratio = self.damping_ratio();
        if (ratio - 1.0).abs() < CRITICAL {
            self.critical(seconds)
        } else if ratio < 1.0 {
            self.swinging(seconds, ratio)
        } else {
            self.creeping(seconds, ratio)
        }
    }

    fn critical(&self, seconds: f64) -> SpringState {
        let frequency = self.natural_frequency();
        let slope = self.velocity - frequency;
        let decay = libm::exp(-frequency * seconds);
        let offset = -1.0 + slope * seconds;
        SpringState {
            value: 1.0 + offset * decay,
            velocity: (slope - frequency * offset) * decay,
        }
    }

    fn swinging(&self, seconds: f64, ratio: f64) -> SpringState {
        let frequency = self.natural_frequency();
        let swing = frequency * libm::sqrt(1.0 - ratio * ratio);
        let cosine_part = -1.0;
        let sine_part = (self.velocity + ratio * frequency * cosine_part) / swing;
        let decay = libm::exp(-ratio * frequency * seconds);
        let (sine, cosine) = (libm::sin(swing * seconds), libm::cos(swing * seconds));
        let offset = decay * (cosine_part * cosine + sine_part * sine);
        let velocity = (sine_part * swing - ratio * frequency * cosine_part) * cosine
            - (cosine_part * swing + ratio * frequency * sine_part) * sine;
        SpringState {
            value: 1.0 + offset,
            velocity: decay * velocity,
        }
    }

    fn creeping(&self, seconds: f64, ratio: f64) -> SpringState {
        let frequency = self.natural_frequency();
        let root = frequency * libm::sqrt(ratio * ratio - 1.0);
        let slow = -ratio * frequency + root;
        let fast = -ratio * frequency - root;
        let fast_part = (self.velocity + slow) / (fast - slow);
        let slow_part = -1.0 - fast_part;
        let slow_decay = libm::exp(slow * seconds);
        let fast_decay = libm::exp(fast * seconds);
        SpringState {
            value: 1.0 + slow_part * slow_decay + fast_part * fast_decay,
            velocity: slow_part * slow * slow_decay + fast_part * fast * fast_decay,
        }
    }

    /// The seconds after which it stays at its end. A scan of thousands of steps: keep the result.
    pub fn settle_time(&self) -> f64 {
        self.settle_time_within(SETTLED)
    }

    /// The seconds after which it stays this close to its end. Slow, as `settle_time`.
    pub fn settle_time_within(&self, tolerance: f64) -> f64 {
        let frequency = self.natural_frequency();
        let horizon = self.settle_horizon(tolerance);
        let step = f64::min(1.0 / 1000.0, horizon / 20_000.0);
        let mut last_move = 0.0;
        let mut seconds = 0.0;
        while seconds <= horizon {
            let state = self.state_at(seconds);
            let is_away = (state.value - 1.0).abs() > tolerance;
            if is_away || state.velocity.abs() > tolerance * frequency {
                last_move = seconds;
            }
            seconds += step;
        }
        f64::min(horizon, last_move + step)
    }

    /// Seconds in which its slowest part has surely died down.
    fn settle_horizon(&self, tolerance: f64) -> f64 {
        let frequency = self.natural_frequency();
        let ratio = self.damping_ratio();
        let rate = if ratio < 1.0 {
            ratio * frequency
        } else {
            frequency * (ratio - libm::sqrt(ratio * ratio - 1.0))
        };
        if rate <= 0.0 {
            return LONGEST_SETTLE;
        }
        let head_start = libm::log(1.0 + self.velocity.abs() / frequency + 1.0);
        f64::min(
            LONGEST_SETTLE,
            (libm::log(1.0 / tolerance) + head_start + 8.0) / rate,
        )
    }
}

/// A spring used as an ease: stretched to settle at the end of a move, and to end exactly at 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FittedSpring {
    spring: Spring,
    seconds: f64,
    end: f64,
}

impl FittedSpring {
    pub fn new(spring: Spring) -> Self {
        let seconds = spring.settle_time();
        Self {
            spring,
            seconds,
            end: spring.value_at(seconds),
        }
    }

    /// How far the value is after `share` of the move. It may pass 1 on the way.
    pub fn at(&self, share: f64) -> f64 {
        if share <= 0.0 {
            0.0
        } else if share >= 1.0 {
            1.0
        } else {
            self.spring.value_at(share * self.seconds) + (1.0 - self.end) * share
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn highest(spring: Spring) -> f64 {
        (0..3000)
            .map(|step| spring.value_at(f64::from(step) / 1000.0))
            .fold(0.0, f64::max)
    }

    #[test]
    fn the_presets_overshoot_as_described() {
        assert!(highest(Spring::SNAP) < 1.01);
        assert!((1.01..1.04).contains(&highest(Spring::SETTLE)));
        assert!((1.09..1.13).contains(&highest(Spring::LAND)));
        assert!((1.41..1.45).contains(&highest(Spring::BOUNCE)));
    }

    #[test]
    fn a_fitted_spring_ends_at_1() {
        let fitted = FittedSpring::new(Spring::LAND);
        assert_eq!((fitted.at(0.0), fitted.at(1.0)), (0.0, 1.0));
        assert!((fitted.at(0.999_999) - 1.0).abs() < 1e-5);
    }
}
