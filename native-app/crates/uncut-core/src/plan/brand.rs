//! A brand kit goes over the whole edit: the theme takes its colours and fonts, and whatever has a
//! colour or a font of its own is moved to the kit's.

use std::collections::BTreeMap;

use serde_json::Value;
use uncut_model::{
    EditSequence, Item, ItemType, JsonField as _, Object, Op, Theme, Track, UpdateProject,
};

use super::desk::Desk;
use super::fields::Fields;
use super::{Plan, Planned};
use crate::text::look_of;

/// Above this difference of its channels a colour has a hue of its own.
const COLOURFUL: f64 = 0.16;
/// A navy or a cream is a ground or a text, whatever its hue.
const NEARLY_BLACK: f64 = 0.45;
const NEARLY_WHITE: f64 = 0.8;
const DARK: f64 = 0.3;
const LIGHT: f64 = 0.62;
/// The theme's name for the font of captions and longer text.
const BODY: &str = "body";
/// What a project without a theme calls its text and its ground.
const PLAIN_TEXT: &str = "#f2f1ee";
const PLAIN_GROUND: &str = "#0a0a0b";

/// What a kit means for an edit, colours as `#rrggbb`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrandLook {
    /// The lighter one of the kit's text and background, so that a title reads over footage.
    pub text: Option<String>,
    pub ground: Option<String>,
    pub muted: Option<String>,
    /// The ones with a hue, the most important first.
    pub accents: Vec<String>,
    pub headline: Option<String>,
    pub body: Option<String>,
    pub mono: Option<String>,
}

fn channels(hex: &str) -> Option<[f64; 3]> {
    let digits = hex.strip_prefix('#')?;
    if !digits.is_ascii() {
        return None;
    }
    let long: String = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        6 => digits.to_owned(),
        _ => return None,
    };
    let number = u32::from_str_radix(&long, 16).ok()?;
    let channel = |shift: u32| f64::from((number >> shift) & 0xff) / 255.0;
    Some([channel(16), channel(8), channel(0)])
}

fn lightness([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn has_hue(colour: [f64; 3]) -> bool {
    let most = colour.iter().copied().fold(0.0, f64::max);
    let least = colour.iter().copied().fold(1.0, f64::min);
    let is_nearly_plain = most <= NEARLY_BLACK || least >= NEARLY_WHITE;
    most - least > COLOURFUL && !is_nearly_plain
}

fn is_named(role: &str, names: &[&str]) -> bool {
    let role = role.to_lowercase();
    names.iter().any(|name| role.contains(name))
}

impl BrandLook {
    /// Colours and font families of a kit, each with its role in the kit's own words.
    pub fn new(colours: &[(&str, &str)], fonts: &[(&str, &str)]) -> Self {
        let read = colours
            .iter()
            .filter_map(|(hex, role)| Some((channels(hex)?, *hex, *role)));
        let read: Vec<_> = read.collect();
        let mut plain: Vec<_> = read.iter().filter(|(it, ..)| !has_hue(*it)).collect();
        plain.sort_by(|a, b| lightness(b.0).total_cmp(&lightness(a.0)));
        let light = plain.first().filter(|(it, ..)| lightness(*it) >= LIGHT);
        let dark = plain.last().filter(|(it, ..)| lightness(*it) <= DARK);
        let is_muted = |role: &str| is_named(role, &["mute", "grey", "gray", "subtle"]);
        let muted = plain
            .iter()
            .find(|(it, _, role)| is_muted(role) || (DARK..LIGHT).contains(&lightness(*it)));
        let mut accents: Vec<_> = read.iter().filter(|(it, ..)| has_hue(*it)).collect();
        accents.sort_by_key(|(_, _, role)| !is_named(role, &["accent", "primary", "brand"]));
        let hex = |found: &(_, &str, _)| found.1.to_lowercase();
        let font = |names: &[&str]| {
            let found = fonts.iter().find(|(_, role)| is_named(role, names));
            found.map(|(family, _)| (*family).to_owned())
        };
        let is_mono = |family: &str| is_named(family, &["mono", "code"]);
        let mono = font(&["mono", "code"]);
        let mono = mono.or_else(|| {
            let mut fonts = fonts.iter().map(|(family, _)| *family);
            fonts.find(|family| is_mono(family)).map(str::to_owned)
        });
        let first = fonts.iter().map(|(family, _)| (*family).to_owned());
        let first = first
            .into_iter()
            .find(|family| Some(family) != mono.as_ref());
        let headline = font(&["head", "title", "display"]).or(first);
        Self {
            text: light.map(|it| hex(it)),
            ground: dark.map(|it| hex(it)),
            muted: muted.map(|it| hex(it)),
            accents: accents.into_iter().map(hex).collect(),
            body: font(&["body", "text", "caption"]).or_else(|| headline.clone()),
            headline,
            mono,
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Over what the project's theme already says.
    fn theme(&self, now: Option<&Theme>) -> Theme {
        let mut theme = now.cloned().unwrap_or_else(Theme::new);
        let colours = [
            ("fg", self.text.as_ref()),
            ("bg", self.ground.as_ref()),
            ("mute", self.muted.as_ref()),
            ("accent", self.accents.first()),
        ];
        let fonts = [
            ("sans", self.headline.as_ref()),
            (BODY, self.body.as_ref()),
            ("mono", self.mono.as_ref()),
        ];
        fn put(into: &mut indexmap::IndexMap<String, String>, all: &[(&str, Option<&String>)]) {
            for (token, value) in all {
                if let Some(value) = value {
                    into.insert((*token).to_owned(), (*value).clone());
                }
            }
        }
        put(theme.colors.get_or_insert_default(), &colours);
        put(theme.fonts.get_or_insert_default(), &fonts);
        theme
    }
}

/// Gives each colour of an item its place in the kit. Two hues of a drawing stay two hues as long
/// as the kit has enough of them.
struct Painter<'a> {
    look: &'a BrandLook,
    /// Whether the theme's tokens are written, as texts know them, or the colours themselves.
    has_tokens: bool,
    hues: BTreeMap<String, usize>,
}

impl Painter<'_> {
    fn hue(&mut self, hex: &str) -> Option<String> {
        let count = self.hues.len();
        let place = *self.hues.entry(hex.to_lowercase()).or_insert(count);
        let accents = &self.look.accents;
        let colour = accents.get(place % accents.len().max(1))?;
        match self.has_tokens && colour == &accents[0] {
            true => Some("accent".to_owned()),
            false => Some(colour.clone()),
        }
    }

    fn plain(&self, colour: [f64; 3]) -> Option<String> {
        let (token, own) = match lightness(colour) {
            light if light >= LIGHT => ("fg", &self.look.text),
            dark if dark <= DARK => ("bg", &self.look.ground),
            _ => ("mute", &self.look.muted),
        };
        let own = own.as_ref()?;
        Some(match self.has_tokens {
            true => token.to_owned(),
            false => own.clone(),
        })
    }

    fn colour(&mut self, hex: &str) -> Option<String> {
        let colour = channels(hex.trim())?;
        match has_hue(colour) {
            true => self.hue(hex),
            false => self.plain(colour),
        }
    }

    fn font(&self, key: &str, now: &str) -> Option<String> {
        let is_mono = is_named(now, &["mono", "code"]);
        let family = match is_mono {
            true => &self.look.mono,
            false if is_named(key, &["body", "caption"]) => &self.look.body,
            false => &self.look.headline,
        };
        family.clone()
    }

    /// Repaints whatever is a colour or a font family in the props of a drawing.
    fn props(&mut self, key: &str, value: &mut Value) {
        match value {
            Value::String(text) => {
                let new = match key.to_lowercase().contains("font") {
                    true => self.font(key, text),
                    false => self.colour(text),
                };
                if let Some(new) = new {
                    *text = new;
                }
            }
            Value::Array(list) => list.iter_mut().for_each(|value| self.props(key, value)),
            Value::Object(fields) => {
                for (key, value) in fields.iter_mut() {
                    self.props(key, value);
                }
            }
            _ => {}
        }
    }
}

fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    (lightness(a) - lightness(b)).abs()
}

impl BrandLook {
    /// The style of a text or of captions. A shadow keeps its colour.
    fn style(&self, item: &Item) -> Option<Value> {
        let mut style = item.style.clone().unwrap_or_default();
        let mut painter = Painter {
            look: self,
            has_tokens: true,
            hues: BTreeMap::new(),
        };
        let is_caption = item.item_type == ItemType::Captions;
        if self.headline.is_some() {
            let own = style.get("font").and_then(Value::as_str);
            let is_mono = own.is_some_and(|font| is_named(font, &["mono", "code"]));
            match (is_mono, is_caption) {
                (true, _) if self.mono.is_none() => {}
                (true, _) => drop(style.insert("font".to_owned(), "mono".into())),
                (false, true) => drop(style.insert("font".to_owned(), BODY.into())),
                (false, false) => drop(style.shift_remove("font")),
            }
        }
        if !is_caption && !style.contains_key("color") {
            let of_look = painter.colour(&look_of(Some(&style)).color);
            of_look.map(|colour| style.insert("color".to_owned(), colour.into()));
        }
        for (key, value) in style.iter_mut() {
            match value {
                Value::String(text) if key.to_lowercase().contains("color") => {
                    if let Some(new) = painter.colour(text) {
                        *text = new;
                    }
                }
                Value::Object(fields) if key != "shadow" && key != "stroke" => {
                    let colour = fields.get("color").and_then(Value::as_str);
                    let new = colour.and_then(|colour| painter.colour(colour));
                    if let Some(new) = new {
                        fields.insert("color".to_owned(), new.into());
                    }
                }
                _ => {}
            }
        }
        self.keep_readable(&mut style);
        if item
            .style
            .as_ref()
            .map_or(style.is_empty(), |own| *own == style)
        {
            return None;
        }
        Some(match style.is_empty() {
            true => Value::Null,
            false => Value::Object(style),
        })
    }

    fn token(&self, value: &str) -> Option<[f64; 3]> {
        let own = match value {
            "fg" => self.text.as_deref().or(Some(PLAIN_TEXT)),
            "bg" => self.ground.as_deref().or(Some(PLAIN_GROUND)),
            "mute" => self.muted.as_deref(),
            "accent" => self.accents.first().map(String::as_str),
            other => Some(other),
        };
        channels(own?)
    }

    /// Letters on a plate of the accent take whichever of light and dark can be read there.
    fn keep_readable(&self, style: &mut Object) {
        let own = style.get("background").and_then(|it| it.get("color"));
        let of_look = look_of(Some(style)).background.as_ref();
        let plate = match style.contains_key("background") {
            true => own.and_then(Value::as_str),
            false => of_look.map(|plate| plate.color.as_str()),
        };
        let is_accent = plate.is_some_and(|plate| self.token(plate).is_some_and(has_hue));
        let Some(plate) = plate.filter(|_| is_accent).and_then(|it| self.token(it)) else {
            return;
        };
        let tokens = ["fg", "bg"].into_iter();
        let read = tokens.filter_map(|token| Some((contrast(self.token(token)?, plate), token)));
        if let Some((_, token)) = read.max_by(|a, b| a.0.total_cmp(&b.0)) {
            style.insert("color".to_owned(), token.into());
        }
    }

    fn drawing(&self, item: &Item, props: Option<Object>) -> Option<Object> {
        let now = props.or_else(|| item.props.clone())?;
        let mut painter = Painter {
            look: self,
            has_tokens: false,
            hues: BTreeMap::new(),
        };
        let mut painted = Value::Object(now.clone());
        painter.props("", &mut painted);
        let Value::Object(painted) = painted else {
            return None;
        };
        let is_changed = |(key, value): &(String, Value)| now.get(key) != Some(value);
        let changed: Vec<_> = painted.into_iter().filter(is_changed).collect();
        if changed.is_empty() {
            return None;
        }
        let mut own = item.props.clone().unwrap_or_default();
        own.extend(changed);
        Some(own)
    }
}

impl Desk {
    /// `props_of` tells what a graphic is drawn with, its script's own values included. Without an
    /// answer only what the item itself says is repainted.
    pub fn apply_brand(
        &self,
        look: &BrandLook,
        props_of: &dyn Fn(&Item) -> Option<Object>,
    ) -> Planned {
        if look.is_empty() {
            return Err("This kit has no colours and no fonts yet.".to_owned());
        }
        let project = self.project();
        let paint = |tracks: &[std::sync::Arc<Track>]| -> Vec<Op> {
            let open = tracks.iter().filter(|track| track.locked != Some(true));
            let items = open.flat_map(|track| &track.items);
            let painted = items.filter_map(|item| match item.item_type {
                ItemType::Text | ItemType::Captions => {
                    let style = look.style(item)?;
                    Some(Fields::new().value("style", style).update(&item.id))
                }
                ItemType::Graphic | ItemType::Component => {
                    let props = look.drawing(item, props_of(item))?;
                    Some(Fields::new().value("props", props.into()).update(&item.id))
                }
                _ => None,
            });
            painted.collect()
        };
        let theme = look.theme(project.theme.as_ref());
        let mut ops = Vec::new();
        if project.theme.as_ref() != Some(&theme) {
            let set = Fields::new().value("theme", theme.to_value()).into_object();
            ops.push(UpdateProject::new(set).into());
        }
        ops.extend(paint(&project.tracks));
        for sequence in project.sequences.iter().flatten() {
            let inside = paint(&sequence.tracks);
            if !inside.is_empty() {
                ops.push(EditSequence::new(sequence.id.clone(), inside).into());
            }
        }
        if ops.is_empty() {
            return Err("The edit already looks like this kit.".to_owned());
        }
        Ok(Plan::new(ops, "Apply the brand kit"))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use uncut_model::Project;

    use super::*;

    fn project() -> Arc<Project> {
        let text = |id: &str, start: u32, style: Value| json!({ "id": id, "type": "text", "start": start, "duration": 30, "text": "Hi", "style": style });
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [],
            "tracks": [
                { "id": "v", "kind": "video", "name": "Main", "role": "main", "items": [] },
                { "id": "t", "kind": "text", "name": "Titles", "items": [
                    text("title", 0, json!({ "font": "Avenir", "color": "#ffffff" })),
                    text("plate", 30, json!({ "color": "#ff0000", "background": { "color": "#ffcc00" } })),
                    { "id": "chart", "type": "graphic", "start": 60, "duration": 30, "src": "graphics/chart.js",
                      "props": { "title": "Sales" } },
                ] },
            ],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    #[test]
    fn a_kit_recolours_texts_and_graphics_and_leaves_them_readable() {
        let look = BrandLook::new(
            &[
                ("#111111", "Text"),
                ("#ffffff", "Background"),
                ("#0a7cff", "Primary"),
                ("#ff5a1f", "Second"),
            ],
            &[("Acme Sans", "Headline"), ("Acme Text", "Body")],
        );
        assert_eq!(look.text.as_deref(), Some("#ffffff"));
        let props = json!({ "title": "Sales", "ground": "#1d3557", "bars": ["#ff0000", "#00ff00"], "font": "Inter" });
        let props_of = |_: &Item| props.as_object().cloned();
        let plan = Desk::new(project()).apply_brand(&look, &props_of).unwrap();
        let sent: Vec<Value> = plan.ops.iter().map(|op| op.to_value()).collect();
        let theme = &sent[0]["set"]["theme"];
        assert_eq!(theme["colors"]["accent"], "#0a7cff");
        assert_eq!(theme["fonts"]["sans"], "Acme Sans");
        let of = |id: &str| sent.iter().find(|op| op["item"] == id).unwrap()["set"].clone();
        assert_eq!(of("title")["style"], json!({ "color": "fg" }));
        assert_eq!(of("plate")["style"]["background"]["color"], "#ff5a1f");
        assert_eq!(of("plate")["style"]["color"], "fg");
        let chart = of("chart")["props"].clone();
        assert_eq!(chart["ground"], "#111111");
        assert_eq!(chart["bars"], json!(["#0a7cff", "#ff5a1f"]));
        assert_eq!(
            (&chart["font"], &chart["title"]),
            (&json!("Acme Sans"), &json!("Sales"))
        );
    }
}
