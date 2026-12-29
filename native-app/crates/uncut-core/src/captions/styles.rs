use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;
use uncut_model::{Canvas, CaptionMode, Item, JsonField, Object};

use super::{DEFAULT_LOOK, caption_height, on_captions};
use crate::plan::fields::Fields;
use crate::plan::{Desk, Plan, Planned};
use crate::text::look_of_preset;

const BLACK: &str = "#000000";
const WHITE: &str = "#FFFFFF";

/// The height of the canvas the samples of the gallery are drawn for.
const SAMPLE_HEIGHT: f64 = 1080.0;

/// A look for captions with everything set. Lengths are shares of the canvas's height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionStyle {
    pub id: &'static str,
    pub name: &'static str,
    /// How the words show, when that belongs to it.
    pub mode: Option<CaptionMode>,
    size: f64,
    weight: f64,
    uppercase: bool,
    color: Option<&'static str>,
    /// The width of a black outline.
    stroke: Option<f64>,
    /// None leaves it to the look.
    shadow: Option<Shadow>,
    background: Option<Background>,
    /// The color of the word being said.
    accent: Option<&'static str>,
    /// Every word said so far is filled.
    karaoke: bool,
    /// The color of a box behind the word being said.
    accent_box: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shadow {
    Off,
    Blurred(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Background {
    Off,
    /// White, one behind each line.
    Paper,
}

const PLAIN: CaptionStyle = CaptionStyle {
    id: "",
    name: "",
    mode: None,
    size: 0.045,
    weight: 600.0,
    uppercase: false,
    color: None,
    stroke: None,
    shadow: None,
    background: None,
    accent: None,
    karaoke: false,
    accent_box: None,
};

const OUTLINED: CaptionStyle = CaptionStyle {
    size: 0.055,
    weight: 800.0,
    color: Some(WHITE),
    stroke: Some(0.005),
    shadow: Some(Shadow::Off),
    background: Some(Background::Off),
    ..PLAIN
};

/// The styles in the order of the gallery.
pub const CAPTION_STYLES: [CaptionStyle; 8] = [
    CaptionStyle {
        id: "box",
        name: "Box",
        ..PLAIN
    },
    CaptionStyle {
        id: "outline",
        name: "Outline",
        stroke: Some(0.006),
        ..OUTLINED
    },
    CaptionStyle {
        id: "karaoke",
        name: "Karaoke",
        mode: Some(CaptionMode::Word),
        accent: Some("#FFD23F"),
        karaoke: true,
        ..OUTLINED
    },
    CaptionStyle {
        id: "highlight",
        name: "Highlight",
        mode: Some(CaptionMode::Word),
        accent: Some("#3DDC84"),
        ..OUTLINED
    },
    CaptionStyle {
        id: "word-box",
        name: "Word box",
        mode: Some(CaptionMode::Word),
        stroke: None,
        shadow: Some(Shadow::Blurred(0.008)),
        accent: Some(WHITE),
        accent_box: Some("#7C5CFF"),
        ..OUTLINED
    },
    CaptionStyle {
        id: "big-yellow",
        name: "Big yellow",
        mode: Some(CaptionMode::Single),
        size: 0.085,
        weight: 900.0,
        uppercase: true,
        color: Some("#FFE14D"),
        stroke: Some(0.008),
        ..OUTLINED
    },
    CaptionStyle {
        id: "minimal",
        name: "Minimal",
        size: 0.038,
        weight: 500.0,
        stroke: None,
        shadow: Some(Shadow::Blurred(0.01)),
        ..OUTLINED
    },
    CaptionStyle {
        id: "card",
        name: "Card",
        size: 0.045,
        weight: 700.0,
        color: Some("#111111"),
        stroke: None,
        background: Some(Background::Paper),
        ..OUTLINED
    },
];

/// The color and the box of the word being said. The outer None leaves a field, the inner one
/// removes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Highlight {
    pub accent: Option<Option<String>>,
    pub karaoke: Option<bool>,
    pub accent_box: Option<Option<String>>,
}

impl CaptionStyle {
    pub fn find(id: &str) -> Option<&'static Self> {
        CAPTION_STYLES.iter().find(|style| style.id == id)
    }

    /// The whole style of captions, whose lengths are shares of this height.
    pub fn fields(&self, height: f64) -> Object {
        let fields = Fields::new()
            .text("preset", DEFAULT_LOOK)
            .number("size", round(height * self.size))
            .number("weight", self.weight)
            .when(self.uppercase, |fields| fields.flag("uppercase", true));
        let fields = with_text(fields, "color", self.color);
        let fields = match self.stroke {
            Some(width) => fields.value("stroke", stroke(height * width)),
            None => fields,
        };
        let fields = match self.shadow {
            Some(shadow) => fields.value("shadow", shadow.value(height)),
            None => fields,
        };
        let fields = match self.background {
            Some(background) => fields.value("background", background.value(height)),
            None => fields,
        };
        with_text(
            with_text(fields, "accent", self.accent)
                .when(self.karaoke, |fields| fields.flag("karaoke", true)),
            "accentBox",
            self.accent_box,
        )
        .text("captionStyle", self.id)
        .into_object()
    }

    /// A few words in this style with one being said, in the middle of a canvas.
    pub fn sample(&self, canvas: &Canvas) -> Option<Item> {
        let mode = self.mode.unwrap_or(CaptionMode::Line);
        let text = match mode {
            CaptionMode::Single => "loud",
            CaptionMode::Line => "Say it loud",
            CaptionMode::Word if self.karaoke => "[[Say it]] loud",
            CaptionMode::Word => "Say [[it]] loud",
        };
        let size = round(SAMPLE_HEIGHT * self.size);
        let line_height = look_of_preset(Some(DEFAULT_LOOK)).line_height;
        let top = round((canvas.height - size * line_height) / 2.0);
        let transform = Fields::new()
            .number("x", 0.0)
            .number("y", top)
            .number("w", canvas.width);
        let item = Fields::new()
            .text("id", &format!("sample-{}", self.id))
            .text("type", "text")
            .number("duration", 1.0)
            .text("text", text)
            .value("style", Value::Object(self.fields(SAMPLE_HEIGHT)))
            .value("transform", transform.into_value());
        Item::from_value(item.into_value()).ok()
    }
}

impl Shadow {
    fn value(self, height: f64) -> Value {
        match self {
            Self::Off => Value::Bool(false),
            Self::Blurred(blur) => Fields::new()
                .number("x", 0.0)
                .number("y", pixels(height * 0.002))
                .number("blur", pixels(height * blur))
                .text("color", BLACK)
                .number("opacity", 0.6)
                .into_value(),
        }
    }
}

impl Background {
    fn value(self, height: f64) -> Value {
        match self {
            Self::Off => Value::Bool(false),
            Self::Paper => Fields::new()
                .text("color", WHITE)
                .number("opacity", 0.94)
                .number("padding", pixels(height * 0.016))
                .number("radius", pixels(height * 0.012))
                .text("wrap", "lines")
                .into_value(),
        }
    }
}

fn with_text(fields: Fields, key: &str, text: Option<&str>) -> Fields {
    match text {
        Some(text) => fields.text(key, text),
        None => fields,
    }
}

fn stroke(width: f64) -> Value {
    Fields::new()
        .number("width", pixels(width))
        .text("color", BLACK)
        .into_value()
}

/// To a tenth of a pixel.
fn pixels(length: f64) -> f64 {
    round(length * 10.0) / 10.0
}

pub(super) fn no_style(id: &str) -> String {
    let known: Vec<_> = CAPTION_STYLES.iter().map(|style| style.id).collect();
    format!(
        "There's no caption style \"{id}\". Styles: {}.",
        known.join(", ")
    )
}

pub(super) fn same_json(a: &Value, b: &Value) -> bool {
    json::stringify(a) == json::stringify(b)
}

impl Desk {
    /// Gives captions a style, and the way its words show when it has one. They stay where they are.
    pub fn style_captions(&self, item: &str, style: &str) -> Planned {
        let captions = on_captions(self, item)?;
        let style = CaptionStyle::find(style).ok_or_else(|| no_style(style))?;
        let fields = Value::Object(style.fields(caption_height(&self.project().canvas)));
        let own = Value::Object(captions.style.clone().unwrap_or_default());
        let own_mode = captions.mode.unwrap_or(CaptionMode::Line);
        let mode = style.mode.filter(|mode| *mode != own_mode);
        let set = Fields::new().when(!same_json(&fields, &own), |set| set.value("style", fields));
        let set = match mode {
            Some(mode) => set.text("mode", &mode.to_string()),
            None => set,
        };
        if set.is_empty() {
            return Ok(Plan::default());
        }
        let summary = format!("Caption style {}", style.name.to_lowercase());
        Ok(Plan::new(vec![set.update(item)], summary))
    }

    /// Changes how the word being said stands out.
    pub fn highlight_captions(&self, item: &str, highlight: &Highlight) -> Planned {
        let captions = on_captions(self, item)?;
        let own = captions.style.clone().unwrap_or_default();
        let mut style = own.clone();
        let text = |text: &Option<String>| text.as_deref().map(Value::from);
        let karaoke = |karaoke: bool| karaoke.then_some(Value::Bool(true));
        let changes = [
            ("accent", highlight.accent.as_ref().map(text)),
            ("karaoke", highlight.karaoke.map(karaoke)),
            ("accentBox", highlight.accent_box.as_ref().map(text)),
        ];
        for (key, change) in changes {
            match change {
                Some(Some(value)) => json::insert(&mut style, key, value),
                Some(None) => {
                    style.shift_remove(key);
                }
                None => {}
            }
        }
        if same_json(&Value::Object(style.clone()), &Value::Object(own)) {
            return Ok(Plan::default());
        }
        let set = if style.is_empty() {
            Fields::new().null("style")
        } else {
            Fields::new().value("style", Value::Object(style))
        };
        Ok(Plan::new(vec![set.update(item)], highlight.summary()))
    }
}

impl Highlight {
    fn summary(&self) -> &'static str {
        let box_color = self.accent_box.as_ref();
        let has_box =
            |color: &Option<String>| color.as_ref().is_some_and(|color| !color.is_empty());
        match (self.karaoke, box_color.map(has_box)) {
            (Some(true), _) => "Karaoke fill in captions",
            (Some(false), _) => "Highlight one word in captions",
            (None, Some(true)) => "Box the speaking caption word",
            (None, Some(false)) => "No box behind the caption word",
            (None, None) => "Caption highlight colour",
        }
    }
}
