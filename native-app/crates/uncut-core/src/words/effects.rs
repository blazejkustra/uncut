//! The effects of a clip in a few words, each with its first setting.

use serde_json::Value;
use uncut_compat::json::is_truthy;
use uncut_compat::number::{round, to_text};
use uncut_model::Object;

use super::update::text_of;
use crate::effects::BUILT_IN_LOOKS;
use crate::params::Params;

enum Setting {
    None,
    /// The key, its lowest, highest and default value, and its unit.
    Number(&'static str, f64, f64, f64, &'static str),
    /// The colour that is keyed out.
    Colour(&'static str, &'static str),
    /// The key, the ids with their names, and the default id.
    Choice(
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static str,
    ),
}

use Setting::{Choice, Colour, Number};

const MODES: &[(&str, &str)] = &[
    ("normal", "normal"),
    ("screen", "screen"),
    ("multiply", "multiply"),
    ("overlay", "overlay"),
    ("add", "add"),
    ("lighten", "lighten"),
    ("darken", "darken"),
];
const SHAPES: &[(&str, &str)] = &[("rectangle", "rectangle"), ("ellipse", "ellipse")];
const SUBJECTS: &[(&str, &str)] = &[("person", "people"), ("subject", "subject")];

const EFFECTS: [(&str, &str, Setting); 18] = [
    (
        "effect.blur",
        "blur",
        Number("amount", 1.0, 60.0, 8.0, "px"),
    ),
    (
        "effect.sharpen",
        "sharpen",
        Number("amount", 0.1, 2.0, 0.6, ""),
    ),
    (
        "effect.vignette",
        "vignette",
        Number("amount", 0.0, 1.0, 0.5, ""),
    ),
    (
        "effect.grain",
        "film grain",
        Number("amount", 0.0, 1.0, 0.35, ""),
    ),
    ("effect.glow", "glow", Number("amount", 0.0, 1.0, 0.5, "")),
    (
        "effect.rgb-split",
        "rgb split",
        Number("amount", 1.0, 40.0, 6.0, "px"),
    ),
    (
        "effect.pixelate",
        "pixelate",
        Number("size", 2.0, 80.0, 16.0, "px"),
    ),
    ("effect.mirror", "mirror", Setting::None),
    (
        "effect.posterize",
        "posterize",
        Number("levels", 2.0, 16.0, 5.0, ""),
    ),
    ("effect.invert", "invert", Setting::None),
    (
        "effect.shake",
        "shake",
        Number("amount", 1.0, 80.0, 12.0, "px"),
    ),
    (
        "effect.zoom-pulse",
        "zoom pulse",
        Number("amount", 0.02, 0.4, 0.08, ""),
    ),
    (
        "effect.letterbox",
        "letterbox",
        Number("ratio", 1.6, 3.0, 2.39, ""),
    ),
    (
        "effect.chroma-key",
        "chroma key",
        Colour("color", "#00ff00"),
    ),
    (
        "effect.blend",
        "blend mode",
        Choice("mode", MODES, "screen"),
    ),
    ("effect.mask", "mask", Choice("shape", SHAPES, "rectangle")),
    (
        "effect.cutout",
        "remove background",
        Choice("mode", SUBJECTS, "person"),
    ),
    (
        "effect.face-blur",
        "face blur",
        Choice("shape", SHAPES, "ellipse"),
    ),
];

const ADJUSTMENTS: [&str; 8] = [
    "exposure",
    "contrast",
    "saturation",
    "temperature",
    "tint",
    "highlights",
    "shadows",
    "vibrance",
];

/// "filter Warm 80%, exposure +0.3 EV, blur 8 px"
pub fn effects_words(effects: &Value) -> String {
    let effects = effects.as_array().map_or(&[][..], Vec::as_slice);
    if effects.is_empty() {
        return "no effects".to_owned();
    }
    let words: Vec<_> = effects.iter().map(effect_words).collect();
    words.join(", ")
}

fn effect_words(effect: &Value) -> String {
    let module = effect["module"].as_str().unwrap_or_default();
    let params = effect["params"].as_object();
    let words = match module {
        "effect.look" => look_words(params),
        "effect.color" => adjustment_words(params),
        "effect.shader" => {
            let param = |key: &str| params.and_then(|params| params.get(key));
            match param("name").and_then(Value::as_str) {
                Some(name) => format!("shader {name}"),
                None => format!("shader {}", text_of(param("shader"))),
            }
        }
        _ => match EFFECTS.iter().find(|(id, ..)| *id == module) {
            Some((_, name, setting)) => match setting_words(setting, params) {
                Some(setting) => format!("{name} {setting}"),
                None => (*name).to_owned(),
            },
            None => return module.to_owned(),
        },
    };
    if effect.get("bypass").is_some_and(is_truthy) {
        format!("{words} (off)")
    } else {
        words
    }
}

fn look_words(params: Option<&Object>) -> String {
    let param = |key: &str| params.and_then(|params| params.get(key));
    let id = text_of(param("look"));
    let built_in = BUILT_IN_LOOKS.iter().find(|look| look.id == id);
    let name = param("label").and_then(Value::as_str);
    let name = name.or(built_in.map(|look| look.name.as_str()));
    let intensity = Params::new(params).number("intensity", 0.0..=1.0, 1.0);
    let intensity = to_text(round(intensity * 100.0));
    format!("filter {} {intensity}%", name.unwrap_or(&id))
}

fn adjustment_words(params: Option<&Object>) -> String {
    let words: Vec<_> = ADJUSTMENTS
        .iter()
        .filter_map(|name| {
            let is_exposure = *name == "exposure";
            let most = if is_exposure { 2.0 } else { 1.0 };
            let value = Params::new(params).number(name, -most..=most, 0.0);
            let sign = if value > 0.0 { "+" } else { "" };
            let value_text = to_text(round(value * 100.0) / if is_exposure { 100.0 } else { 1.0 });
            let unit = if is_exposure { " EV" } else { "" };
            (value != 0.0).then(|| format!("{name} {sign}{value_text}{unit}"))
        })
        .collect();
    if words.is_empty() {
        "no adjustments".to_owned()
    } else {
        words.join(", ")
    }
}

fn setting_words(setting: &Setting, params: Option<&Object>) -> Option<String> {
    let params = Params::new(params);
    match *setting {
        Setting::None => None,
        Number(key, least, most, default, unit) => {
            let value = params.number(key, least..=most, default);
            let value = to_text(round(value * 100.0) / 100.0);
            Some(format!("{value} {unit}").trim_end().to_owned())
        }
        Colour(key, default) => {
            let colour = params.colour(key).and(params.text(key));
            Some(colour.unwrap_or(default).to_lowercase())
        }
        Choice(key, choices, default) => {
            let name = |id: &str| choices.iter().find(|(choice, _)| *choice == id);
            let chosen = params.text(key).and_then(name).or_else(|| name(default));
            chosen.map(|(_, name)| (*name).to_owned())
        }
    }
}
