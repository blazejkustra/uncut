//! Emoji: which letters are drawn in colour, and the pictures their fonts hold for them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use image::ImageFormat;
use kurbo::Rect;
use parley::FontContext;
use parley::style::{FontFamily, FontFamilyName, GenericFamily};
use peniko::FontData;
use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapGlyph, BitmapStrikes, Origin};
use skrifa::instance::Size;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use unicode_segmentation::UnicodeSegmentation;

use crate::draw::Bitmap;

const FAMILY: &str = if cfg!(target_os = "macos") {
    "Apple Color Emoji"
} else {
    "Noto Color Emoji"
};
const TEXT_STYLE: char = '\u{fe0e}';
const EMOJI_STYLE: char = '\u{fe0f}';
/// The signs below U+1F000 that are emoji without being asked to.
const EMOJI_SIGNS: &str = "⌚⌛⏩⏪⏫⏬⏰⏳◽◾☔☕♈♉♊♋♌♍♎♏♐♑♒♓♿⚓⚡⚪⚫⚽⚾⛄⛅⛎⛔⛪⛲⛳⛵⛺⛽\
                           ✅✊✋✨❌❎❓❔❕❗➕➖➗➰➿⬛⬜⭐⭕";

/// Every emoji names its font, or one of the text's own fonts draws it without colour.
pub(super) fn family() -> FontFamily<'static> {
    FontFamily::List(
        vec![
            FontFamilyName::named(FAMILY),
            FontFamilyName::Generic(GenericFamily::Emoji),
        ]
        .into(),
    )
}

/// Whether a font here has pictures for them.
pub(super) fn has_font(fonts: &mut FontContext) -> bool {
    let FontContext {
        collection,
        source_cache,
    } = fonts;
    let named = collection.family_id(FAMILY);
    let generic: Vec<_> = collection.generic_families(GenericFamily::Emoji).collect();
    named.into_iter().chain(generic).any(|family| {
        let family = collection.family(family);
        family.is_some_and(|family| {
            let font = family.default_font();
            font.is_some_and(|font| {
                let data = font.load(Some(source_cache));
                data.is_some_and(|data| has_pictures(&FontData::new(data, font.index())))
            })
        })
    })
}

/// Whether a text has letters that need an emoji font.
pub fn has_emoji(text: &str) -> bool {
    !ranges(text).is_empty()
}

pub(super) fn ranges(text: &str) -> Vec<Range<usize>> {
    if text.is_ascii() {
        return Vec::new();
    }
    let clusters = text.grapheme_indices(true);
    let emoji = clusters.filter(|(_, cluster)| is_emoji(cluster));
    emoji
        .map(|(start, cluster)| start..start + cluster.len())
        .collect()
}

fn is_emoji(cluster: &str) -> bool {
    if cluster.contains(TEXT_STYLE) {
        return false;
    }
    cluster.contains(EMOJI_STYLE)
        || cluster.chars().any(|letter| {
            ('\u{1f000}'..='\u{1faff}').contains(&letter) || EMOJI_SIGNS.contains(letter)
        })
}

/// The pictures of glyphs, decoded once.
#[derive(Default)]
pub(crate) struct Bitmaps {
    decoded: HashMap<(u64, u32, u32), Option<Arc<Bitmap>>>,
}

impl Bitmaps {
    pub(crate) fn of(&mut self, font: &FontData, glyph: u32) -> Option<Arc<Bitmap>> {
        let key = (font.data.id(), font.index, glyph);
        let decode = || decoded(font, glyph).map(Arc::new);
        self.decoded.entry(key).or_insert_with(decode).clone()
    }
}

/// The font's pictures, if that is how it draws its letters.
fn strikes(font: &FontData) -> Option<BitmapStrikes<'_>> {
    let font = FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let strikes = font.bitmap_strikes();
    let is_drawn = matches!(
        strikes.format(),
        Some(BitmapFormat::Sbix | BitmapFormat::Cbdt)
    );
    is_drawn.then_some(strikes)
}

pub(super) fn has_pictures(font: &FontData) -> bool {
    strikes(font).is_some()
}

fn largest(strikes: BitmapStrikes<'_>, glyph: u32) -> Option<BitmapGlyph<'_>> {
    strikes.glyph_for_size(Size::unscaled(), GlyphId::new(glyph))
}

fn decoded(font: &FontData, glyph: u32) -> Option<Bitmap> {
    let glyph = largest(strikes(font)?, glyph)?;
    let BitmapData::Png(png) = glyph.data else {
        return None;
    };
    let mut picture = image::load_from_memory_with_format(png, ImageFormat::Png)
        .ok()?
        .into_rgba8();
    for pixel in picture.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let times_alpha = |value: u8| ((u16::from(value) * u16::from(a) + 127) / 255) as u8;
        pixel.0 = [times_alpha(r), times_alpha(g), times_alpha(b), a];
    }
    Some(Bitmap {
        size: picture.dimensions(),
        place: place_of(&glyph, picture.dimensions(), strikes(font)?.format()),
        rgba: picture.into_raw(),
    })
}

/// Where the picture lies for a letter 1 pixel tall, from its origin.
fn place_of(
    glyph: &BitmapGlyph,
    (width, height): (u32, u32),
    format: Option<BitmapFormat>,
) -> Rect {
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = 1.0 / f64::from(glyph.ppem_y);
    let from_bottom = match glyph.placement_origin {
        Origin::BottomLeft => height,
        Origin::TopLeft => 0.0,
    };
    // Apple sets its emoji an eighth of their size below the baseline, which no table says.
    let lowered = if format == Some(BitmapFormat::Sbix) {
        0.125
    } else {
        0.0
    };
    let x = f64::from(glyph.inner_bearing_x) * scale;
    let y = lowered - (f64::from(glyph.inner_bearing_y) + from_bottom) * scale;
    Rect::new(x, y, x + width * scale, y + height * scale)
}
