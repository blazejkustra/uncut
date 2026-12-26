use std::sync::{Mutex, PoisonError};

use parley::FontContext;
use parley::fontique::{
    Attributes, FallbackKey, FontStyle, FontWeight, FontWidth, Query, QueryFamily, QueryFont,
    QueryStatus, Script,
};
use parley::style::GenericFamily;
use usvg::{Font, FontData, FontFamily, FontKey, FontResolver};

use super::Fonts;

/// Asked one after another for a letter that none of the named fonts has.
const SCRIPTS: [&[u8; 4]; 13] = [
    b"Latn", b"Hani", b"Kana", b"Hang", b"Arab", b"Hebr", b"Deva", b"Thai", b"Cyrl", b"Grek",
    b"Beng", b"Taml", b"Armn",
];

/// The fonts of a text inside an SVG: the same ones as for any other text.
pub(crate) struct DrawingFonts(Mutex<Chosen>);

struct Chosen {
    context: FontContext,
    /// A key is a place in this list.
    fonts: Vec<QueryFont>,
}

impl DrawingFonts {
    pub(crate) fn new(fonts: &Fonts) -> Self {
        Self(Mutex::new(Chosen {
            context: fonts.context(),
            fonts: Vec::new(),
        }))
    }

    fn with<T>(&self, choose: impl FnOnce(&mut Chosen) -> T) -> T {
        choose(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Chosen {
    fn find(
        &mut self,
        font: &Font,
        script: Option<Script>,
        letter: Option<char>,
        used: &[FontKey],
    ) -> Option<FontKey> {
        let mut query = self
            .context
            .collection
            .query(&mut self.context.source_cache);
        query.set_families(font.families().iter().map(family_of));
        query.set_attributes(attributes_of(font));
        if let Some(script) = script {
            query.set_fallbacks(FallbackKey::new(script, None));
        }
        let used: Vec<_> = used.iter().map(|key| &self.fonts[key.0 as usize]).collect();
        let found = first(&mut query, |candidate| {
            letter.is_none_or(|letter| has_letter(candidate, letter))
                && !used.iter().any(|known| is_same(known, candidate))
        })?;
        drop(query);
        Some(self.key_of(found))
    }

    fn key_of(&mut self, font: QueryFont) -> FontKey {
        let place = self.fonts.iter().position(|known| is_same(known, &font));
        let place = place.unwrap_or_else(|| {
            self.fonts.push(font);
            self.fonts.len() - 1
        });
        FontKey(place as u64)
    }
}

fn first(query: &mut Query, fits: impl Fn(&QueryFont) -> bool) -> Option<QueryFont> {
    let mut found = None;
    query.matches_with(|candidate| {
        if !fits(candidate) {
            return QueryStatus::Continue;
        }
        found = Some(candidate.clone());
        QueryStatus::Stop
    });
    found
}

fn has_letter(font: &QueryFont, letter: char) -> bool {
    let charmap = font.charmap();
    charmap.is_some_and(|charmap| charmap.map(letter).is_some())
}

fn is_same(a: &QueryFont, b: &QueryFont) -> bool {
    a.blob.id() == b.blob.id() && a.index == b.index
}

fn family_of(family: &FontFamily) -> QueryFamily<'_> {
    QueryFamily::Generic(match family {
        FontFamily::Named(name) => return QueryFamily::Named(name),
        FontFamily::Serif => GenericFamily::Serif,
        FontFamily::SansSerif => GenericFamily::SansSerif,
        FontFamily::Cursive => GenericFamily::Cursive,
        FontFamily::Fantasy => GenericFamily::Fantasy,
        FontFamily::Monospace => GenericFamily::Monospace,
    })
}

fn attributes_of(font: &Font) -> Attributes {
    let style = match font.style() {
        usvg::FontStyle::Normal => FontStyle::Normal,
        usvg::FontStyle::Italic => FontStyle::Italic,
        usvg::FontStyle::Oblique => FontStyle::Oblique(None),
    };
    let weight = FontWeight::new(f32::from(font.weight()));
    Attributes::new(FontWidth::NORMAL, style, weight)
}

impl FontResolver for DrawingFonts {
    fn select_font(&self, font: &Font) -> Option<FontKey> {
        let latin = Script::from_bytes(*SCRIPTS[0]);
        self.with(|chosen| chosen.find(font, Some(latin), None, &[]))
    }

    fn select_fallback(&self, letter: char, font: &Font, used: &[FontKey]) -> Option<FontKey> {
        let mut scripts = SCRIPTS.iter().map(|script| Script::from_bytes(**script));
        self.with(|chosen| {
            scripts.find_map(|script| chosen.find(font, Some(script), Some(letter), used))
        })
    }

    fn load(&self, key: FontKey) -> Option<FontData> {
        let blob = self.with(|chosen| chosen.fonts.get(key.0 as usize).cloned())?;
        Some(FontData::new(blob.blob, blob.index))
    }
}
