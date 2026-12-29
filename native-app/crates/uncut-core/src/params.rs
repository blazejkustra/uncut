use std::ops::RangeInclusive;

use serde_json::Value;
use uncut_model::Object;

/// The params of a module. What is missing or no use gives a default, what is too large a limit.
#[derive(Clone, Copy)]
pub(crate) struct Params<'a>(Option<&'a Object>);

impl<'a> Params<'a> {
    pub fn new(params: Option<&'a Object>) -> Self {
        Self(params)
    }

    pub fn get(self, key: &str) -> Option<&'a Value> {
        self.0?.get(key)
    }

    pub fn number(self, key: &str, limits: RangeInclusive<f64>, default: f64) -> f64 {
        clamped(self.get(key), limits, default)
    }

    /// None when it is missing or no number.
    pub fn optional_number(self, key: &str, limits: RangeInclusive<f64>) -> Option<f64> {
        let number = self.get(key)?.as_f64()?;
        Some(number.clamp(*limits.start(), *limits.end()))
    }

    pub fn text(self, key: &str) -> Option<&'a str> {
        self.get(key)?.as_str()
    }

    /// A colour as #rrggbb.
    pub fn colour(self, key: &str) -> Option<[f32; 3]> {
        let digits = self.text(key)?.strip_prefix('#')?;
        let is_hex = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        let number = u32::from_str_radix(digits, 16).ok()?;
        (digits.len() == 6 && is_hex).then(|| {
            let [_, r, g, b] = number.to_be_bytes();
            [r, g, b].map(|channel| f32::from(channel) / 255.0)
        })
    }

    /// The different whole numbers of a list, in its order.
    pub fn whole_numbers(self, key: &str, most: usize) -> Vec<u32> {
        let list = self.get(key).and_then(Value::as_array);
        let mut numbers = Vec::new();
        for number in list.into_iter().flatten().filter_map(Value::as_f64) {
            let whole = number as u32;
            if f64::from(whole) == number && !numbers.contains(&whole) && numbers.len() < most {
                numbers.push(whole);
            }
        }
        numbers
    }
}

pub(crate) fn clamped(value: Option<&Value>, limits: RangeInclusive<f64>, default: f64) -> f64 {
    let number = value.and_then(Value::as_f64);
    number.map_or(default, |number| {
        number.clamp(*limits.start(), *limits.end())
    })
}
