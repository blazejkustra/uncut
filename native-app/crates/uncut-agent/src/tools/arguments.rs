//! What a call was given, read as the TypeScript app reads it.

use serde_json::Value;
use uncut_compat::text::trim;

use super::Arguments;

const LARGEST_WHOLE: f64 = 9_007_199_254_740_991.0;

/// Null counts as given.
pub(super) fn given<'a>(arguments: &'a Arguments, name: &str) -> Option<&'a Value> {
    arguments.get(name)
}

pub(super) fn text<'a>(arguments: &'a Arguments, name: &str) -> Option<&'a str> {
    arguments.get(name)?.as_str()
}

/// Without the space around it. None when nothing is left.
pub(super) fn words<'a>(arguments: &'a Arguments, name: &str) -> Option<&'a str> {
    text(arguments, name)
        .map(trim)
        .filter(|text| !text.is_empty())
}

/// 5 and 5.0, but not 5.5.
pub(super) fn whole(value: &Value) -> Option<i64> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && number.abs() <= LARGEST_WHOLE).then_some(number as i64)
}

/// A whole number from 0.
pub(super) fn count(value: &Value) -> Option<i64> {
    whole(value).filter(|number| *number >= 0)
}

pub(super) fn is_on(arguments: &Arguments, name: &str) -> bool {
    arguments.get(name) == Some(&Value::Bool(true))
}

/// The texts of a list. What isn't a text is left out.
pub(super) fn texts(arguments: &Arguments, name: &str) -> Option<Vec<String>> {
    let list = arguments.get(name)?.as_array()?;
    Some(
        list.iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    )
}

/// Refuses anything but true, false and nothing.
pub(super) fn check_flag(arguments: &Arguments, name: &str) -> Result<(), String> {
    match arguments.get(name) {
        None | Some(Value::Bool(_)) => Ok(()),
        Some(_) => Err(format!("{name} must be true or false.")),
    }
}
