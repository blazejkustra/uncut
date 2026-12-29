//! Letters that a font lacks, and the fonts that draw them instead.

use std::sync::Arc;

use peniko::FontData;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider as _};
use unicode_segmentation::UnicodeSegmentation as _;

use super::{FontName, Fonts, Run, TextAlign, TextEngine, TextNode, TextStyle, TextWidth, emoji};
use crate::node::{Color, Fill};

const SIZE: f64 = 16.0;

/// Letters of a text that come from another font than the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandIn {
    /// The font that lacks them.
    pub lacking: String,
    /// None where no font here has them, so that boxes are drawn.
    pub family: Option<String>,
    pub letters: Vec<String>,
}

impl Fonts {
    /// Nothing for a text in the system's own font, which has others for other scripts.
    pub fn stand_ins(&self, fonts: &Arc<[FontName]>, text: &str) -> Vec<StandIn> {
        let mut found: Vec<StandIn> = Vec::new();
        if text.is_ascii() || !matches!(fonts.first(), Some(FontName::Named(_))) {
            return found;
        }
        let mut engine = TextEngine::new(self);
        let latin = engine.lay_out(&plain("a", fonts));
        let Some(main) = latin.runs.first().map(|run| &run.font) else {
            return found;
        };
        let lacking = family_of(main).unwrap_or_default();
        let emoji = emoji::ranges(text);
        let laid = engine.lay_out(&plain(text, fonts));
        for run in &laid.runs {
            let is_main = is_same(&run.font, main);
            for glyph in run.glyphs.iter().filter(|glyph| glyph.id == 0 || !is_main) {
                let byte = glyph.byte as usize;
                let letter = text[byte..].graphemes(true).next().unwrap_or_default();
                if letter.trim().is_empty() || emoji.iter().any(|range| range.contains(&byte)) {
                    continue;
                }
                let family = drawn_by(run, glyph.id);
                let place = found.iter().position(|it| it.family == family);
                let place = place.unwrap_or_else(|| {
                    found.push(StandIn {
                        lacking: lacking.clone(),
                        family,
                        letters: Vec::new(),
                    });
                    found.len() - 1
                });
                let letters = &mut found[place].letters;
                if !letters.iter().any(|known| known == letter) {
                    letters.push(letter.to_owned());
                }
            }
        }
        found
    }
}

/// Glyph 0 is the box of a font without the letter.
fn drawn_by(run: &Run, glyph: u32) -> Option<String> {
    (glyph != 0).then(|| family_of(&run.font).unwrap_or_else(|| "another font".to_owned()))
}

fn is_same(one: &FontData, other: &FontData) -> bool {
    one.index == other.index && one.data.as_ref() == other.data.as_ref()
}

fn family_of(font: &FontData) -> Option<String> {
    let font = FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let named = |id| font.localized_strings(id).english_or_first();
    let name = named(StringId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| named(StringId::FAMILY_NAME))?;
    Some(name.to_string().trim_start_matches('.').to_owned())
}

fn plain(text: &str, fonts: &Arc<[FontName]>) -> TextNode {
    let style = TextStyle {
        fonts: Arc::clone(fonts),
        size: SIZE,
        weight: 400.0,
        italic: false,
        line_height: 1.0,
        letter_spacing: 0.0,
        tabular: false,
        align: TextAlign::Left,
        width: TextWidth::Unbroken,
        max_lines: None,
    };
    TextNode {
        text: text.into(),
        style,
        spans: [].into(),
        fill: Fill::Solid(Color([0.0, 0.0, 0.0, 1.0])),
        stroke: None,
        shadow: None,
        panel: None,
        parts: Vec::new(),
    }
}
