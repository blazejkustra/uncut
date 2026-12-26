//! Values that more than one node takes.

use std::sync::Arc;

use rquickjs::Value;
use uncut_scene::{Blend, Cap, Color, Fill, Fit, Glow, Place, Shadow, Stop, Stroke};

use super::fields::{Field, Names, Props, described};
use crate::color::parse_color;
use crate::error::{Fault, Read, fault};

pub(super) const WHITE: Color = Color([1.0; 4]);
const STROKE_WIDTH: f64 = 2.0;
const SHADOW: Shadow = Shadow {
    x: 0.0,
    y: 0.0,
    blur: 24.0,
    color: Color([0.0, 0.0, 0.0, 0.4]),
};
const GLOW_BLUR: f64 = 24.0;
/// Reaches the edges of the box.
const RADIAL_RADIUS: [f64; 2] = [0.5, 0.5];

pub(crate) fn number(value: &Value) -> Read<f64> {
    match value.as_number() {
        Some(number) if number.is_finite() => Ok(number),
        Some(number) => fault(format!("must be a finite number, got {number}")),
        None => fault(format!("must be a number, got {}", described(value))),
    }
}

pub(super) fn positive(value: &Value) -> Read<f64> {
    number(value).map(|number| number.max(0.0))
}

pub(super) fn share(value: &Value) -> Read<f64> {
    number(value).map(|number| number.clamp(0.0, 1.0))
}

pub(super) fn whole(value: &Value) -> Read<usize> {
    positive(value).map(|number| number as usize)
}

pub(super) fn flag(value: &Value) -> Read<bool> {
    value
        .as_bool()
        .ok_or_else(|| Fault::new(format!("must be true or false, got {}", described(value))))
}

/// A number is a text too.
pub(super) fn string(value: &Value) -> Read<Arc<str>> {
    if let Some(text) = value.as_string() {
        return Ok(text.to_string_lossy()?.into());
    }
    match value.as_number() {
        Some(number) => Ok(uncut_compat::number::to_text(number).into()),
        None => fault(format!("must be a text, got {}", described(value))),
    }
}

pub(super) fn list<'js, T>(
    value: &Value<'js>,
    mut read: impl FnMut(&Value<'js>) -> Read<T>,
) -> Read<Vec<T>> {
    let Some(list) = value.as_array() else {
        return fault(format!("must be a list, got {}", described(value)));
    };
    let entry = |index| read(&list.get(index)?).map_err(|fault: Fault| fault.in_entry(index));
    (0..list.len()).map(entry).collect()
}

pub(super) fn numbers<const N: usize>(value: &Value) -> Read<[f64; N]> {
    let found = list(value, number)?;
    let count = found.len();
    let wrong = |_| Fault::new(format!("must be a list of {N} numbers, got {count}"));
    found.try_into().map_err(wrong)
}

/// One number for all, or one for each.
pub(super) fn one_or_all<const N: usize>(value: &Value) -> Read<[f64; N]> {
    if value.is_array() {
        numbers(value)
    } else {
        Ok([number(value)?; N])
    }
}

pub(super) fn one_of<T: Copy>(value: &Value, known: &[(&str, T)]) -> Read<T> {
    let text = string(value)?;
    let found = known.iter().find(|(name, _)| *name == &*text);
    found.map(|(_, own)| *own).ok_or_else(|| {
        let names: Vec<&str> = known.iter().map(|(name, _)| *name).collect();
        Fault::new(format!("{text:?} is unknown: use {}", names.join(", ")))
    })
}

pub(super) fn color(value: &Value) -> Read<Color> {
    let Some(text) = value.as_string() else {
        return fault(format!("must be a colour, got {}", described(value)));
    };
    parse_color(&text.to_string_lossy()?).map_err(Fault::new)
}

fn stops(value: &Value) -> Read<Vec<Stop>> {
    let stops = list(value, |stop| match stop.as_array() {
        Some(pair) if pair.len() == 2 => {
            let at = number(&pair.get(0)?).map_err(|fault| fault.in_entry(0))?;
            let color = color(&pair.get(1)?).map_err(|fault| fault.in_entry(1))?;
            Ok((Some(at), color))
        }
        Some(_) => fault("must be a colour or [0.3, \"#fff\"]"),
        None => Ok((None, color(stop)?)),
    })?;
    if stops.len() < 2 {
        return fault("needs two colours or more");
    }
    let last = (stops.len() - 1) as f64;
    let placed = stops.into_iter().enumerate();
    let mut before = 0.0_f64;
    Ok(placed
        .map(|(index, (at, color))| {
            before = at.unwrap_or(index as f64 / last).max(before);
            (before as f32, color)
        })
        .collect())
}

pub(super) fn fill<'js>(value: &Value<'js>, names: &Names<'js>) -> Read<Fill> {
    const FIELDS: &[Field] = &[Field::Linear, Field::Radial, Field::Conic, Field::Stops];
    if !value.is_object() {
        return color(value).map(Fill::Solid);
    }
    let own = Props::of(value, names, &[FIELDS])?;
    let linear = own.read(Field::Linear, number)?;
    let conic = own.read(Field::Conic, number)?;
    let radial = own.read(Field::Radial, |center| {
        if center.is_array() {
            numbers(center)
        } else {
            Ok([0.5, 0.5])
        }
    })?;
    let stops = own.need(Field::Stops, "[\"#4a9eff\", \"#8fc4ff\"]", stops)?;
    match (linear, radial, conic) {
        (Some(angle), None, None) => Ok(Fill::Linear { angle, stops }),
        (None, Some(center), None) => Ok(Fill::Radial {
            center,
            radius: RADIAL_RADIUS,
            stops,
        }),
        (None, None, Some(angle)) => Ok(Fill::Conic {
            center: [0.5, 0.5],
            angle,
            stops,
        }),
        _ => fault("needs one of linear, radial and conic"),
    }
}

pub(super) fn stroke<'js>(value: &Value<'js>, names: &Names<'js>) -> Read<Stroke> {
    const FIELDS: &[Field] = &[Field::Width, Field::Color, Field::Cap, Field::Dash];
    const CAPS: &[(&str, Cap)] = &[
        ("round", Cap::Round),
        ("butt", Cap::Butt),
        ("square", Cap::Square),
    ];
    let is_short = !value.is_object();
    if is_short {
        return Ok(Stroke {
            cap: Cap::Round,
            ..Stroke::new(STROKE_WIDTH, fill(value, names)?)
        });
    }
    let own = Props::of(value, names, &[FIELDS])?;
    let color = own.read(Field::Color, |color| fill(color, names))?;
    Ok(Stroke {
        width: own.read(Field::Width, positive)?.unwrap_or(STROKE_WIDTH),
        fill: color.unwrap_or(Fill::Solid(WHITE)),
        cap: own
            .read(Field::Cap, |cap| one_of(cap, CAPS))?
            .unwrap_or(Cap::Round),
        dash: own.read(Field::Dash, dash)?.unwrap_or_default(),
    })
}

pub(super) fn dash(value: &Value) -> Read<Vec<f64>> {
    list(value, positive)
}

pub(super) fn shadow<'js>(value: &Value<'js>, names: &Names<'js>) -> Read<Shadow> {
    const FIELDS: &[Field] = &[Field::X, Field::Y, Field::Blur, Field::Color];
    let own = Props::of(value, names, &[FIELDS])?;
    Ok(Shadow {
        x: own.read(Field::X, number)?.unwrap_or(SHADOW.x),
        y: own.read(Field::Y, number)?.unwrap_or(SHADOW.y),
        blur: own.read(Field::Blur, positive)?.unwrap_or(SHADOW.blur),
        color: own.read(Field::Color, color)?.unwrap_or(SHADOW.color),
    })
}

pub(super) fn glow<'js>(value: &Value<'js>, names: &Names<'js>) -> Read<Glow> {
    const FIELDS: &[Field] = &[Field::Blur, Field::Color, Field::Strength];
    let own = Props::of(value, names, &[FIELDS])?;
    Ok(Glow {
        blur: own.read(Field::Blur, positive)?.unwrap_or(GLOW_BLUR),
        color: own.read(Field::Color, color)?,
        strength: own.read(Field::Strength, positive)?.unwrap_or(1.0),
    })
}

pub(super) fn anchor(value: &Value) -> Read<[f64; 2]> {
    const PLACES: &[(&str, [f64; 2])] = &[
        ("center", [0.5, 0.5]),
        ("top-left", [0.0, 0.0]),
        ("top", [0.5, 0.0]),
        ("top-right", [1.0, 0.0]),
        ("left", [0.0, 0.5]),
        ("right", [1.0, 0.5]),
        ("bottom-left", [0.0, 1.0]),
        ("bottom", [0.5, 1.0]),
        ("bottom-right", [1.0, 1.0]),
    ];
    if value.is_array() {
        numbers(value)
    } else {
        one_of(value, PLACES)
    }
}

pub(super) fn blend(value: &Value) -> Read<Blend> {
    const BLENDS: &[(&str, Blend)] = &[
        ("normal", Blend::Normal),
        ("multiply", Blend::Multiply),
        ("screen", Blend::Screen),
        ("overlay", Blend::Overlay),
        ("darken", Blend::Darken),
        ("lighten", Blend::Lighten),
        ("add", Blend::Add),
        ("difference", Blend::Difference),
        ("soft-light", Blend::SoftLight),
        ("hard-light", Blend::HardLight),
    ];
    one_of(value, BLENDS)
}

pub(super) fn place_across(value: &Value) -> Read<Place> {
    const PLACES: &[(&str, Place)] = &[
        ("start", Place::Start),
        ("center", Place::Center),
        ("end", Place::End),
        ("stretch", Place::Stretch),
    ];
    one_of(value, PLACES)
}

pub(super) fn place_along(value: &Value) -> Read<Place> {
    const PLACES: &[(&str, Place)] = &[
        ("start", Place::Start),
        ("center", Place::Center),
        ("end", Place::End),
        ("between", Place::Between),
    ];
    one_of(value, PLACES)
}

/// A number, or how much on the left and right, and at the top and bottom.
pub(super) fn padding(value: &Value) -> Read<[f64; 2]> {
    one_or_all(value).map(|sides: [f64; 2]| sides.map(|side| side.max(0.0)))
}

pub(super) fn fit(value: &Value) -> Read<Fit> {
    const FITS: &[(&str, Fit)] = &[
        ("cover", Fit::Cover),
        ("contain", Fit::Contain),
        ("fill", Fit::Fill),
    ];
    one_of(value, FITS)
}
