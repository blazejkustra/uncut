use std::sync::LazyLock;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_model::Theme;

use crate::builtin::TEXT_LOOK_MANIFESTS;

/// How a text looks where its item doesn't say so itself.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLook {
    /// Share of the canvas's height.
    pub size: f64,
    pub weight: f64,
    pub font: String,
    /// In em, as the lengths of the stroke, the shadow and the background.
    pub tracking: f64,
    pub line_height: f64,
    pub color: String,
    pub align: Option<Align>,
    pub uppercase: bool,
    /// Shares of the canvas's width (x, w) and height (y).
    pub x: f64,
    pub y: f64,
    pub w: Option<f64>,
    /// As wide as the canvas between its safe margins.
    pub span: bool,
    pub stroke: Option<Stroke>,
    pub shadow: Option<Shadow>,
    /// The soft shadow every text once had. Only without another shadow.
    pub legacy_shadow: bool,
    pub background: Option<Background>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// In em in a look, in canvas pixels on a text. So are the other lengths.
    pub width: f64,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub blur: Option<f64>,
    pub color: Option<String>,
    pub opacity: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Background {
    pub color: String,
    pub opacity: Option<f64>,
    pub padding: Option<f64>,
    pub radius: Option<f64>,
    /// Around each line instead of around the text.
    pub around_lines: bool,
}

static LOOKS: LazyLock<IndexMap<&str, TextLook>> = LazyLock::new(|| {
    let looks = TEXT_LOOK_MANIFESTS.iter().map(|manifest| {
        let id = manifest["id"].as_str().unwrap_or_default();
        (id, TextLook::from_manifest(&manifest["look"]))
    });
    looks.collect()
});

static PLAIN: LazyLock<TextLook> = LazyLock::new(|| TextLook {
    size: 0.08,
    weight: 600.0,
    font: "sans".to_owned(),
    tracking: -0.02,
    line_height: 1.05,
    color: "fg".to_owned(),
    align: None,
    uppercase: false,
    x: 0.08,
    y: 0.42,
    w: None,
    span: false,
    stroke: None,
    shadow: None,
    legacy_shadow: true,
    background: None,
});

/// The look of a built-in preset, else a plain one.
pub fn look_of_preset(preset: Option<&str>) -> &'static TextLook {
    let look = preset.and_then(|preset| LOOKS.get(preset));
    look.unwrap_or(&PLAIN)
}

/// The fonts that Uncut's own looks and components are designed in, and the theme's names for them.
const HOUSE_FONTS: [(&str, &str); 2] = [("DM Sans", "sans"), ("DM Mono", "mono")];

/// The font of a look or a component: the theme's own takes the place of the one it is designed in.
pub fn house_font<'a>(designed: &'a str, theme: Option<&Theme>) -> &'a str {
    let house = HOUSE_FONTS.iter().find(|(family, _)| *family == designed);
    let fonts = theme.and_then(|theme| theme.fonts.as_ref());
    let is_named = |token: &&str| {
        let own = fonts.and_then(|fonts| fonts.get(*token));
        own.is_some_and(|family| !family.is_empty())
    };
    let token = house.map(|(_, token)| *token).filter(is_named);
    token.unwrap_or(designed)
}

impl TextLook {
    /// Reads the `look` of a text style's manifest.
    pub fn from_manifest(look: &Value) -> Self {
        let number = |key: &str| look[key].as_f64();
        Self {
            size: number("size").unwrap_or_default(),
            weight: number("weight").unwrap_or_default(),
            font: text_in(look, "font").unwrap_or_else(|| "sans".to_owned()),
            tracking: number("tracking").unwrap_or(0.0),
            line_height: number("lineHeight").unwrap_or(1.1),
            color: text_in(look, "color").unwrap_or_else(|| "fg".to_owned()),
            align: look["align"].as_str().and_then(Align::parse),
            uppercase: look["uppercase"] == true,
            x: number("x").unwrap_or_default(),
            y: number("y").unwrap_or_default(),
            w: number("w"),
            span: look["span"] == true,
            stroke: Stroke::in_value(&look["stroke"]),
            shadow: Shadow::in_value(&look["shadow"]),
            legacy_shadow: look["legacyShadow"] == true,
            background: Background::in_value(&look["background"]),
        }
    }
}

impl Align {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "left" => Some(Self::Left),
            "center" => Some(Self::Center),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

impl Stroke {
    /// None without a width.
    pub(super) fn in_value(value: &Value) -> Option<Self> {
        Some(Self {
            width: value["width"].as_f64()?,
            color: text_in(value, "color"),
        })
    }
}

impl Shadow {
    /// None when it says nothing.
    pub(super) fn in_value(value: &Value) -> Option<Self> {
        let says_something = ["x", "y", "blur", "color", "opacity"]
            .iter()
            .any(|key| value.get(key).is_some());
        says_something.then(|| Self {
            x: value["x"].as_f64(),
            y: value["y"].as_f64(),
            blur: value["blur"].as_f64(),
            color: text_in(value, "color"),
            opacity: value["opacity"].as_f64(),
        })
    }
}

impl Background {
    /// None without a colour.
    pub(super) fn in_value(value: &Value) -> Option<Self> {
        Some(Self {
            color: text_in(value, "color")?,
            opacity: value["opacity"].as_f64(),
            padding: value["padding"].as_f64(),
            radius: value["radius"].as_f64(),
            around_lines: value["wrap"] == "lines",
        })
    }
}

fn text_in(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_owned)
}
