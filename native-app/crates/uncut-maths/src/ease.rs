use uncut_compat::number::pow;

/// How a value speeds up and slows down on its way. All but `Linear` are cubic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ease {
    Linear,
    In,
    Out,
    InOut,
}

impl Ease {
    /// How far the value is after `share` (0 to 1) of the time.
    pub fn at(self, share: f64) -> f64 {
        match self {
            Self::Linear => share,
            Self::In => pow(share, 3.0),
            Self::Out => 1.0 - pow(1.0 - share, 3.0),
            Self::InOut if share < 0.5 => 4.0 * pow(share, 3.0),
            Self::InOut => 1.0 - pow(-2.0 * share + 2.0, 3.0) / 2.0,
        }
    }

    /// The integral of `at` from 0 to `share`.
    pub fn area(self, share: f64) -> f64 {
        match self {
            Self::Linear => pow(share, 2.0) / 2.0,
            Self::In => pow(share, 4.0) / 4.0,
            Self::Out => share - (1.0 - pow(1.0 - share, 4.0)) / 4.0,
            Self::InOut if share < 0.5 => pow(share, 4.0),
            Self::InOut => share - 0.5 + pow(2.0 - 2.0 * share, 4.0) / 16.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EASES: [Ease; 4] = [Ease::Linear, Ease::In, Ease::Out, Ease::InOut];

    #[test]
    fn eases_go_from_0_to_1() {
        for ease in EASES {
            assert_eq!((ease.at(0.0), ease.at(1.0)), (0.0, 1.0), "{ease:?}");
        }
    }

    #[test]
    fn the_area_is_the_sum_of_the_values() {
        const STEPS: u32 = 20_000;
        for ease in EASES {
            for end in [0.3, 0.5, 0.8, 1.0] {
                let width = end / f64::from(STEPS);
                let sum: f64 = (0..STEPS)
                    .map(|step| ease.at((f64::from(step) + 0.5) * width) * width)
                    .sum();
                assert!((ease.area(end) - sum).abs() < 1e-8, "{ease:?} to {end}");
            }
        }
    }
}
