//! What a call of `brand_write` makes of a kit.

use serde_json::Value;
use uncut_compat::text::{hex, trim};
use uncut_protocol::agent::BrandFieldChange;
use uncut_protocol::{
    BrandColour, BrandFile, BrandFont, BrandKit, BrandLogos, BrandPage, BrandStyle, StyleColour,
};

use super::super::Arguments;
use super::super::arguments::{given, text, texts, words};
use crate::js::head;

const MOST_TEXTS: usize = 40;

/// What the agent gave. Its logos and fonts are in the kit's folder already.
#[derive(Default)]
pub struct Given {
    pub arguments: Arguments,
    pub logos: BrandLogos,
    /// Of an import.
    pub files: Vec<BrandFile>,
    pub page: Option<BrandPage>,
}

impl Given {
    pub fn added_to(&self, kit: &BrandKit) -> Result<BrandKit, String> {
        let mut kit = kit.clone();
        self.set_words(&mut kit);
        if let Some(colours) = given(&self.arguments, "colors").and_then(Value::as_array) {
            let known: Vec<_> = colours.iter().filter_map(colour).collect();
            if known.is_empty() && !colours.is_empty() {
                return Err("colors need hex values like #0b1d3a.".into());
            }
            kit.colors = known;
        }
        if let Some(fonts) = given(&self.arguments, "fonts").and_then(Value::as_array) {
            let known = &kit.fonts;
            kit.fonts = fonts
                .iter()
                .filter_map(|asked| font(asked, known))
                .collect();
        }
        if let Some(asked) = given(&self.arguments, "style") {
            kit.style = Some(style(asked)?);
        }
        let BrandLogos { light, dark, mark } = self.logos.clone();
        kit.logos = BrandLogos {
            light: light.or(kit.logos.light),
            dark: dark.or(kit.logos.dark),
            mark: mark.or(kit.logos.mark),
        };
        let page = self.page.clone().map(|page| only_new(page, &kit));
        kit.take(&self.files, page.as_ref());
        Ok(kit)
    }

    fn set_words(&self, kit: &mut BrandKit) {
        let given = &self.arguments;
        if let Some(name) = words(given, "name") {
            kit.name = head(name, 80);
        }
        if let Some(tone) = text(given, "tone") {
            kit.tone = head(tone, 4000);
        }
        if let Some(about) = text(given, "about") {
            kit.about = Some(head(trim(about), 2000)).filter(|about| !about.is_empty());
        }
        let lists = [
            ("taglines", &mut kit.taglines),
            ("urls", &mut kit.urls),
            ("dos", &mut kit.dos),
            ("donts", &mut kit.donts),
        ];
        for (name, list) in lists {
            if let Some(mut asked) = texts(given, name) {
                asked.retain(|text| !trim(text).is_empty());
                asked.truncate(MOST_TEXTS);
                *list = asked;
            }
        }
    }
}

/// A page never adds to the colours and fonts that a kit has.
fn only_new(mut page: BrandPage, kit: &BrandKit) -> BrandPage {
    if !kit.colors.is_empty() {
        page.colors.clear();
    }
    if !kit.fonts.is_empty() {
        page.fonts.clear();
    }
    page
}

fn some(value: &Value, length: usize) -> Option<String> {
    let text = head(trim(value.as_str()?), length);
    (!text.is_empty()).then_some(text)
}

fn colour(asked: &Value) -> Option<BrandColour> {
    Some(BrandColour {
        hex: hex(asked["hex"].as_str()?)?,
        role: some(&asked["role"], 60).unwrap_or_else(|| "accent".into()),
        name: some(&asked["name"], 60),
    })
}

/// A family that had a file keeps it.
fn font(asked: &Value, known: &[BrandFont]) -> Option<BrandFont> {
    let family = some(&asked["family"], 80)?;
    let is_same = |font: &&BrandFont| font.family.to_lowercase() == family.to_lowercase();
    let known = known.iter().filter(is_same).find_map(|it| it.file.clone());
    let weight = asked["weight"].as_f64().filter(|weight| *weight > 0.0);
    Some(BrandFont {
        role: some(&asked["role"], 40).unwrap_or_else(|| "body".into()),
        weight: weight.map(|weight| weight.round() as u16),
        file: some(&asked["file"], 2000).or(known),
        family,
    })
}

fn style(asked: &Value) -> Result<BrandStyle, String> {
    let style = serde_json::from_value::<BrandStyle>(asked.clone());
    let mut style = style.map_err(
        |_| "style is { palette, type, shotLengths, transitions, camera, grain, notes? }.",
    )?;
    let palette = style.palette.into_iter();
    let palette = palette.filter_map(|colour| {
        let hex = hex(&colour.hex)?;
        Some(StyleColour { hex, ..colour })
    });
    style.palette = palette.collect();
    if style.palette.is_empty() {
        return Err("style.palette needs hex colours like #0b1d3a.".into());
    }
    Ok(style)
}

/// The colours and fonts that a kit had and that would be others. A font file for a family that is
/// there changes nothing.
pub fn changes(before: &BrandKit, after: &BrandKit) -> Vec<BrandFieldChange> {
    let colours = |kit: &BrandKit| kit.colors.iter().map(of_colour).collect::<Vec<_>>();
    let fonts = |kit: &BrandKit| kit.fonts.iter().map(of_font).collect::<Vec<_>>();
    let fields = [
        ("Colours", colours(before), colours(after)),
        ("Fonts", fonts(before), fonts(after)),
    ];
    let changed = fields.into_iter().filter(|(_, before, after)| {
        let lower = |lines: &[String]| lines.join("\n").to_lowercase();
        !before.is_empty() && lower(before) != lower(after)
    });
    let changed = changed.map(|(field, before, after)| BrandFieldChange {
        field: field.to_owned(),
        before,
        after,
    });
    changed.collect()
}

fn of_colour(colour: &BrandColour) -> String {
    let name = colour.name.as_ref().map(|name| format!(" ({name})"));
    format!("{} {}{}", colour.hex, colour.role, name.unwrap_or_default())
}

fn of_font(font: &BrandFont) -> String {
    let weight = font.weight.map(|weight| format!(" {weight}"));
    let weight = weight.unwrap_or_default();
    format!("{} for {}{weight}", font.family, font.role)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn given(arguments: Value) -> Given {
        Given {
            arguments: arguments.as_object().cloned().unwrap(),
            ..Given::default()
        }
    }

    #[test]
    fn only_what_a_kit_had_and_loses_is_a_change() {
        let empty = BrandKit::default();
        let first = given(json!({
            "colors": [{ "hex": "#ABC", "role": "background" }],
            "fonts": [{ "family": "Inter", "role": "body", "file": "Inter.ttf" }],
        }));
        let kit = first.added_to(&empty).unwrap();
        assert_eq!(kit.colors[0].hex, "#aabbcc");
        assert!(changes(&empty, &kit).is_empty());

        let same =
            given(json!({ "fonts": [{ "family": "inter", "role": "body" }], "tone": "Dry" }));
        let same = same.added_to(&kit).unwrap();
        assert_eq!(same.fonts[0].file.as_deref(), Some("Inter.ttf"));
        assert!(changes(&kit, &same).is_empty());

        let other = given(json!({ "colors": [{ "hex": "#112233", "role": "accent" }] }));
        let changed = changes(&kit, &other.added_to(&kit).unwrap());
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].before, ["#aabbcc background"]);
        assert_eq!(changed[0].after, ["#112233 accent"]);
    }
}
