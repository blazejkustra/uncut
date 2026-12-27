//! The names of all fields, and what to say about one that isn't there.

use std::collections::HashMap;

use rquickjs::object::Filter;
use rquickjs::{Atom, Ctx, Value};
use smallvec::SmallVec;

use crate::error::{Fault, Read, fault};

macro_rules! fields {
    ($($field:ident $name:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Field { $($field),* }

        const ALL: &[(Field, &str)] = &[$((Field::$field, $name)),*];
    };
}

fields! {
    Align "align", Anchor "anchor", Angle "angle", Arcs "arcs", At "at",
    BackdropBlur "backdropBlur", Background "background", Bevel "bevel", Blend "blend", Blur "blur",
    Camera "camera", Cap "cap", Chars "chars", Clip "clip", Color "color", Colors "colors",
    Conic "conic", Count "count", D "d", Dash "dash", Depth "depth", Dot "dot", Dots "dots",
    Emissive "emissive", Environment "environment", Fill "fill", Fit "fit", Focus "focus",
    Font "font", Fov "fov", From "from", Gap "gap", Glow "glow", H "h", Height "height", Id "id",
    Inner "inner", Intensity "intensity", Italic "italic", Justify "justify",
    LetterSpacing "letterSpacing", Lights "lights", Linear "linear", LineHeight "lineHeight",
    Map "map", Mask "mask", Material "material", MaxLines "maxLines", Media "media",
    Metalness "metalness", Name "name", Opacity "opacity", Origin "origin", Out "out",
    Padding "padding", Params "params", Perspective "perspective", Points "points",
    Position "position", Progress "progress", Props "props", R "r", Radial "radial",
    Radius "radius", Rim "rim", Rotate "rotate", RotateX "rotateX", RotateY "rotateY",
    Rotation "rotation", Roughness "roughness", Scale "scale", Seed "seed", Shadow "shadow",
    Size "size", SkewX "skewX", Speed "speed", Sphere "sphere", Spread "spread", Src "src",
    Stops "stops", Strength "strength", Stroke "stroke", Tabular "tabular", Target "target",
    Text "text", Tilt "tilt", Time "time", Tint "tint", To "to", Trim "trim", Tube "tube",
    Type "type", Unlit "unlit", Velocity "velocity", W "w", Weight "weight", Wgsl "wgsl",
    Width "width", Words "words", Wrap "wrap", X "x", Y "y",
}

/// What others call these fields.
const ALIASES: &[(&str, &str)] = &[
    ("alignItems", "align"),
    ("alpha", "opacity"),
    ("background", "fill"),
    ("backgroundColor", "fill"),
    ("blendMode", "blend"),
    ("borderRadius", "radius"),
    ("color", "material"),
    ("color", "fill"),
    ("colour", "color"),
    ("content", "text"),
    ("end", "out"),
    ("fill", "color"),
    ("fill", "material"),
    ("fontFamily", "font"),
    ("fontSize", "size"),
    ("fontWeight", "weight"),
    ("height", "h"),
    ("justifyContent", "justify"),
    ("left", "x"),
    ("map", "material"),
    ("metalness", "material"),
    ("roughness", "material"),
    ("lineCap", "cap"),
    ("rotate", "rotation"),
    ("rotateX", "rotation"),
    ("rotateY", "rotation"),
    ("rotation", "rotate"),
    ("rx", "radius"),
    ("start", "at"),
    ("strokeWidth", "stroke"),
    ("textAlign", "align"),
    ("top", "y"),
    ("tracking", "letterSpacing"),
    ("url", "src"),
    ("w", "width"),
    ("width", "w"),
    ("x", "position"),
    ("y", "position"),
];
const CLOSEST: usize = 2;

/// Finds a field by the engine's own number for its name.
pub(crate) struct Names<'js>(HashMap<Atom<'js>, Field>);

impl<'js> Names<'js> {
    pub fn new(ctx: &Ctx<'js>) -> rquickjs::Result<Self> {
        let named = ALL
            .iter()
            .map(|(field, name)| Ok((Atom::from_str(ctx.clone(), name)?, *field)));
        Ok(Self(named.collect::<rquickjs::Result<_>>()?))
    }
}

/// The fields that an object has. Those without a value count as left out.
pub(crate) struct Props<'js>(SmallVec<[(Field, Value<'js>); 12]>);

impl<'js> Props<'js> {
    pub fn of(value: &Value<'js>, names: &Names<'js>, allowed: &[&[Field]]) -> Read<Self> {
        let Some(object) = value
            .as_object()
            .filter(|_| !value.is_array() && !value.is_function())
        else {
            return fault(format!("must be an object, got {}", described(value)));
        };
        let mut own = SmallVec::new();
        for entry in object.own_props::<Atom, Value>(Filter::default()) {
            let (name, value) = entry?;
            if value.is_undefined() || value.is_null() {
                continue;
            }
            let is_allowed = |field: &&Field| allowed.iter().any(|some| some.contains(field));
            match names.0.get(&name).filter(is_allowed) {
                Some(field) => own.push((*field, value)),
                None => {
                    let name = name.to_string()?;
                    let message = format!("unknown field{}", suggestion(&name, allowed));
                    return Err(Fault::new(message).in_field(&name));
                }
            }
        }
        Ok(Self(own))
    }

    pub fn has(&self, wanted: Field) -> bool {
        self.0.iter().any(|(field, _)| *field == wanted)
    }

    pub fn read<T>(
        &self,
        wanted: Field,
        read: impl FnOnce(&Value<'js>) -> Read<T>,
    ) -> Read<Option<T>> {
        let found = self.0.iter().find(|(field, _)| *field == wanted);
        let read = found.map(|(_, value)| read(value)).transpose();
        read.map_err(|fault| fault.in_field(name_of(wanted)))
    }

    pub fn need<T>(
        &self,
        wanted: Field,
        example: &str,
        read: impl FnOnce(&Value<'js>) -> Read<T>,
    ) -> Read<T> {
        self.read(wanted, read)?.ok_or_else(|| {
            Fault::new(format!("is missing, such as {example}")).in_field(name_of(wanted))
        })
    }
}

pub(crate) fn name_of(field: Field) -> &'static str {
    ALL.iter()
        .find(|(own, _)| *own == field)
        .map_or("", |(_, name)| name)
}

fn suggestion(name: &str, allowed: &[&[Field]]) -> String {
    let known: Vec<&str> = allowed
        .iter()
        .flat_map(|some| some.iter().map(|field| name_of(*field)))
        .collect();
    let alias = ALIASES
        .iter()
        .find(|(other, own)| *other == name && known.contains(own));
    if let Some((_, own)) = alias {
        return format!(", did you mean {own}?");
    }
    let closest = known.iter().map(|own| (distance(name, own), own)).min();
    match closest {
        Some((away, own)) if away <= CLOSEST && away < own.len() => {
            format!(", did you mean {own}?")
        }
        _ => format!(". It takes {}", known.join(", ")),
    }
}

/// How many letters have to change to turn one word into the other.
fn distance(from: &str, to: &str) -> usize {
    let to: Vec<char> = to.chars().collect();
    let mut line: Vec<usize> = (0..=to.len()).collect();
    for (index, letter) in from.chars().enumerate() {
        let mut diagonal = line[0];
        line[0] = index + 1;
        for (column, other) in to.iter().enumerate() {
            let changed = diagonal + usize::from(!letter.eq_ignore_ascii_case(other));
            diagonal = line[column + 1];
            line[column + 1] = changed.min(line[column] + 1).min(diagonal + 1);
        }
    }
    line[to.len()]
}

pub(crate) fn described(value: &Value) -> String {
    const MOST_SHOWN: usize = 40;
    if let Some(text) = value
        .as_string()
        .and_then(|text| text.to_string_lossy().ok())
    {
        let shown: String = text.chars().take(MOST_SHOWN).collect();
        return format!("{shown:?}");
    }
    if let Some(number) = value.as_number() {
        return uncut_compat::number::to_text(number);
    }
    match value.as_bool() {
        Some(flag) => flag.to_string(),
        None if value.is_undefined() => "undefined".to_owned(),
        None if value.is_null() => "null".to_owned(),
        None if value.is_array() => "a list".to_owned(),
        None if value.is_function() => "a function".to_owned(),
        None if value.is_object() => "an object".to_owned(),
        None => format!("a {}", value.type_name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_name_leads_to_the_right_one() {
        let text: &[Field] = &[Field::Text, Field::Color, Field::Size, Field::X];
        for (name, own) in [
            ("colour", "color"),
            ("fontSize", "size"),
            ("Text", "text"),
            ("sise", "size"),
        ] {
            assert_eq!(suggestion(name, &[text]), format!(", did you mean {own}?"));
        }
        let all = suggestion("banana", &[text]);
        assert_eq!(all, ". It takes text, color, size, x");
    }
}
