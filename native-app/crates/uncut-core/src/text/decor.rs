use serde_json::Value;
use uncut_model::Object;

use super::look::{Background, Shadow, Stroke, TextLook};

/// What is drawn around the letters of a text, in canvas pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextDecor {
    pub stroke: Option<Stroke>,
    pub shadow: Option<Shadow>,
    /// The soft shadow every text once had. A project with `text_looks` goes without it.
    pub legacy_shadow: bool,
    pub background: Option<Background>,
}

/// What an item's style says about a part of its decor.
enum Styled<T> {
    /// `false`: none, whatever the look has.
    Off,
    /// Nothing, or nothing that can be drawn.
    Unset,
    Set(T),
}

impl<T> Styled<T> {
    fn read(style: Option<&Object>, key: &str, read: fn(&Value) -> Option<T>) -> Self {
        match style.and_then(|style| style.get(key)) {
            Some(Value::Bool(false)) => Self::Off,
            Some(value) => read(value).map_or(Self::Unset, Self::Set),
            None => Self::Unset,
        }
    }

    fn or(self, look: Option<T>) -> Option<T> {
        match self {
            Self::Off => None,
            Self::Unset => look,
            Self::Set(own) => Some(own),
        }
    }
}

impl TextDecor {
    /// The item's own, else its look's, for letters `size` pixels tall.
    pub fn new(style: Option<&Object>, look: &TextLook, size: f64) -> Self {
        let pixels = |length: Option<f64>| length.map(|length| length * size);
        let look_stroke = look.stroke.clone().map(|stroke| Stroke {
            width: stroke.width * size,
            ..stroke
        });
        let look_shadow = look.shadow.clone().map(|shadow| Shadow {
            x: pixels(shadow.x),
            y: pixels(shadow.y),
            blur: pixels(shadow.blur),
            ..shadow
        });
        let look_background = look.background.clone().map(|background| Background {
            padding: pixels(background.padding),
            radius: pixels(background.radius),
            ..background
        });
        let stroke = Styled::read(style, "stroke", Stroke::in_value).or(look_stroke);
        let own_shadow = Styled::read(style, "shadow", Shadow::in_value);
        let is_shadow_off = matches!(own_shadow, Styled::Off);
        let shadow = own_shadow.or(look_shadow);
        Self {
            stroke: stroke.filter(|stroke| stroke.width > 0.0),
            legacy_shadow: look.legacy_shadow && shadow.is_none() && !is_shadow_off,
            shadow,
            background: Styled::read(style, "background", Background::in_value).or(look_background),
        }
    }
}
