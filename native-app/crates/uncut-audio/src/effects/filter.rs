use uncut_core::sound::{Coefficients, Filter as Settings};

use crate::RATE;

/// A band of an equaliser.
#[derive(Clone, Debug)]
pub struct Filter {
    numbers: Coefficients,
    /// What it remembers of each side.
    sides: [[f64; 2]; 2],
}

impl Filter {
    pub fn new(settings: &Settings) -> Self {
        Self {
            numbers: settings.coefficients(f64::from(RATE)),
            sides: [[0.0; 2]; 2],
        }
    }

    pub fn set(&mut self, settings: &Settings) {
        self.numbers = settings.coefficients(f64::from(RATE));
    }

    pub fn process(&mut self, sound: &mut [[f32; 2]]) {
        let Coefficients { b, a } = self.numbers;
        for sample in sound {
            for (side, [first, second]) in sample.iter_mut().zip(&mut self.sides) {
                let given = f64::from(*side);
                let out = b[0] * given + *first;
                *first = b[1] * given - a[0] * out + *second;
                *second = b[2] * given - a[1] * out;
                *side = out as f32;
            }
        }
    }
}
