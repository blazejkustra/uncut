//! What an equaliser and a compressor do to a level, for their graphs. The curves are those of the
//! Audio EQ Cookbook, which the mix follows too.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2, TAU};

use uncut_model::ModuleUse;

use crate::values::effects::{COMPRESS, DENOISE, EQUALISER, Param, VOICE};

const RATE: f64 = 48_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    LowCut,
    HighCut,
    LowShelf,
    HighShelf,
    Bell,
}

/// One filter of an equaliser.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    shape: Shape,
    hz: f64,
    sharpness: f64,
    db: f64,
}

impl Band {
    /// The gain at a frequency, in decibels.
    fn at(&self, hz: f64) -> f64 {
        let turn = TAU * self.hz.min(RATE / 2.0 - 1.0) / RATE;
        let (sin, cos) = turn.sin_cos();
        let amp = 10_f64.powf(self.db / 40.0);
        let wide = sin / (2.0 * self.sharpness);
        let (b, a) = match self.shape {
            Shape::LowCut => ([(1.0 + cos) / 2.0, -(1.0 + cos)], [1.0 + wide, 1.0 - wide]),
            Shape::HighCut => ([(1.0 - cos) / 2.0, 1.0 - cos], [1.0 + wide, 1.0 - wide]),
            Shape::Bell => return self.bell(hz, wide, cos, amp),
            Shape::LowShelf => return shelf(hz, sin, cos, amp, 1.0),
            Shape::HighShelf => return shelf(hz, sin, cos, amp, -1.0),
        };
        gain([b[0], b[1], b[0]], [a[0], -2.0 * cos, a[1]], hz)
    }

    fn bell(&self, hz: f64, wide: f64, cos: f64, amp: f64) -> f64 {
        gain(
            [1.0 + wide * amp, -2.0 * cos, 1.0 - wide * amp],
            [1.0 + wide / amp, -2.0 * cos, 1.0 - wide / amp],
            hz,
        )
    }
}

/// `side` is 1 for the low shelf and -1 for the high one.
fn shelf(hz: f64, sin: f64, cos: f64, amp: f64, side: f64) -> f64 {
    let slope = SQRT_2 * amp.sqrt() * sin;
    let (more, less) = (amp + 1.0, amp - 1.0);
    let cos = side * cos;
    gain(
        [
            amp * (more - less * cos + slope),
            side * 2.0 * amp * (less - more * cos),
            amp * (more - less * cos - slope),
        ],
        [
            more + less * cos + slope,
            side * -2.0 * (less + more * cos),
            more + less * cos - slope,
        ],
        hz,
    )
}

/// The gain of a second-order filter at a frequency.
fn gain(b: [f64; 3], a: [f64; 3], hz: f64) -> f64 {
    let turn = TAU * hz / RATE;
    let size = |c: [f64; 3]| {
        let along = c[0] + c[1] * turn.cos() + c[2] * (2.0 * turn).cos();
        let across = c[1] * turn.sin() + c[2] * (2.0 * turn).sin();
        along * along + across * across
    };
    10.0 * (size(b) / size(a)).log10()
}

/// The number an effect has for a parameter, as the interface shows it.
pub fn number_of(used: &ModuleUse, param: &Param) -> f64 {
    let kept = used.params.as_ref();
    let kept = kept.and_then(|it| it.get(param.key)?.as_f64());
    let shown = kept.map_or(param.default, |value| value * param.times);
    shown.clamp(param.range.0, param.range.1)
}

fn named(used: &ModuleUse, key: &str) -> f64 {
    let params = [&EQUALISER, &COMPRESS, &VOICE, &DENOISE].into_iter();
    let mut params = params.flat_map(|it| it.params);
    let param = params.find(|it| it.module == used.module && it.key == key);
    param.map_or(0.0, |param| number_of(used, param))
}

pub fn bands_of(used: &ModuleUse) -> Vec<Band> {
    let band = |shape, hz, sharpness, db| Band {
        shape,
        hz,
        sharpness,
        db,
    };
    if used.module == VOICE.module {
        let amount = named(used, "amount") / 100.0;
        return vec![
            band(Shape::LowCut, 80.0, FRAC_1_SQRT_2, 0.0),
            band(Shape::Bell, 3500.0, 0.9, 2.0 + 4.0 * amount),
        ];
    }
    let now = |key: &str| named(used, key);
    let has = |key: &str| used.params.as_ref().is_some_and(|it| it.contains_key(key));
    let mut bands = vec![
        band(Shape::LowShelf, now("lowHz"), 1.0, now("lowGainDb")),
        band(Shape::Bell, now("midHz"), now("midQ"), now("midGainDb")),
        band(Shape::HighShelf, now("highHz"), 1.0, now("highGainDb")),
    ];
    bands.retain(|band| band.db != 0.0);
    if has("lowCutHz") {
        bands.push(band(Shape::LowCut, now("lowCutHz"), FRAC_1_SQRT_2, 0.0));
    }
    if has("highCutHz") {
        bands.push(band(Shape::HighCut, now("highCutHz"), FRAC_1_SQRT_2, 0.0));
    }
    bands
}

pub fn response(bands: &[Band], hz: f64) -> f64 {
    bands.iter().map(|band| band.at(hz)).sum()
}

/// How a compressor answers a steady level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Squeeze {
    pub threshold: f64,
    pub ratio: f64,
    pub makeup: f64,
}

impl Squeeze {
    pub fn of(used: &ModuleUse) -> Self {
        Self {
            threshold: named(used, "thresholdDb"),
            ratio: named(used, "ratio"),
            makeup: named(used, "makeupDb"),
        }
    }

    pub fn out(&self, level: f64) -> f64 {
        let over = level - self.threshold;
        let kept = match over > 0.0 {
            true => self.threshold + over / self.ratio,
            false => level,
        };
        kept + self.makeup
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uncut_model::JsonField as _;

    fn used(value: serde_json::Value) -> ModuleUse {
        ModuleUse::from_value(value).unwrap()
    }

    #[test]
    fn a_band_does_what_it_says_at_its_frequency() {
        let eq = used(json!({ "module": "audio.eq", "params": {
            "lowGainDb": 6, "midGainDb": -9, "midHz": 2000, "highGainDb": 4
        } }));
        let bands = bands_of(&eq);
        assert_eq!(bands.len(), 3);
        assert!((bands[1].at(2000.0) + 9.0).abs() < 0.01);
        assert!((bands[0].at(20.0) - 6.0).abs() < 0.1);
        assert!(bands[0].at(8000.0).abs() < 0.05);
        assert!((bands[2].at(20_000.0) - 4.0).abs() < 0.3);
        assert!(bands[2].at(200.0).abs() < 0.05);
    }

    #[test]
    fn a_cut_is_three_decibels_down_at_its_frequency() {
        let eq = used(json!({ "module": "audio.eq", "params": { "lowCutHz": 100 } }));
        let bands = bands_of(&eq);
        assert!((response(&bands, 100.0) + 3.01).abs() < 0.02);
        assert!(response(&bands, 25.0) < -23.0);
        assert!(response(&bands, 2000.0).abs() < 0.01);
    }

    #[test]
    fn a_compressor_holds_back_what_is_over_its_threshold() {
        let squeeze = Squeeze::of(&used(json!({ "module": "audio.compressor" })));
        assert_eq!(squeeze.out(-30.0), -30.0);
        assert_eq!(squeeze.out(-18.0 + 9.0), -15.0);
    }
}
