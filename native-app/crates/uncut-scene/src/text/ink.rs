//! How far the outlines of letters reach.

use kurbo::Rect;
use peniko::FontData;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use super::{LetterHeights, PlacedGlyph, Run};

/// The box around the outlines of glyphs of one run.
pub(super) fn ink_of(
    font: &FontData,
    size: f32,
    coords: &[i16],
    skew: f64,
    glyphs: &[PlacedGlyph],
) -> Option<Rect> {
    let font = FontRef::from_index(font.data.as_ref(), font.index).ok()?;
    let coords: Vec<_> = coords
        .iter()
        .map(|coord| NormalizedCoord::from_bits(*coord))
        .collect();
    let metrics = font.glyph_metrics(Size::new(size), LocationRef::new(&coords));
    let boxes = glyphs.iter().filter_map(|glyph| {
        let bounds = metrics.bounds(GlyphId::new(glyph.id))?;
        let (top, bottom) = (-f64::from(bounds.y_max), -f64::from(bounds.y_min));
        let (left, right) = (f64::from(bounds.x_min), f64::from(bounds.x_max));
        let leans = [-top * skew, -bottom * skew];
        let ink = Rect::new(
            left + leans[0].min(leans[1]),
            top,
            right + leans[0].max(leans[1]),
            bottom,
        );
        Some(ink + kurbo::Vec2::new(f64::from(glyph.x), f64::from(glyph.y)))
    });
    boxes.reduce(|all, one| all.union(one))
}

/// None for a font that doesn't tell.
pub(super) fn heights_of(run: &Run) -> Option<LetterHeights> {
    let font = FontRef::from_index(run.font.data.as_ref(), run.font.index).ok()?;
    let coords: Vec<_> = run
        .coords
        .iter()
        .map(|coord| NormalizedCoord::from_bits(*coord))
        .collect();
    let metrics = font.metrics(Size::new(run.size), LocationRef::new(&coords));
    Some(LetterHeights {
        small: metrics.x_height?.into(),
        capital: metrics.cap_height?.into(),
    })
}
