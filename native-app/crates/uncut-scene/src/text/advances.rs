//! Where letters stand to a fraction of a font's units. Shaping rounds the width of each letter of
//! a variable font to whole units, browsers don't.

use skrifa::instance::NormalizedCoord;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::hvar::Hvar;
use skrifa::{FontRef, GlyphId};

use super::shape::SpanBrush;

pub(super) struct Fractions<'a> {
    widths: Option<Hvar<'a>>,
    coords: Vec<NormalizedCoord>,
    /// Pixels.
    unit: f64,
}

impl<'a> Fractions<'a> {
    pub(super) fn of(run: &parley::Run<'a, SpanBrush>) -> Self {
        let font = run.font();
        let font = FontRef::from_index(font.data.as_ref(), font.index).ok();
        let units = font
            .as_ref()
            .and_then(|font| font.head().ok())
            .map_or(1000, |head| head.units_per_em());
        let coords = run.normalized_coords().iter();
        let coords = coords.map(|coord| NormalizedCoord::from_bits(coord.to_bits()));
        Self {
            widths: font.and_then(|font| font.hvar().ok()),
            coords: coords.collect(),
            unit: f64::from(run.font_size()) / f64::from(units.max(1)),
        }
    }

    /// What rounding took from the width of a letter, in pixels.
    pub(super) fn lost(&self, glyph: u32) -> f64 {
        let widths = self.widths.as_ref();
        let delta =
            widths.and_then(|widths| widths.advance_delta(GlyphId::new(glyph), &self.coords));
        delta.map_or(0.0, |delta| {
            let delta = delta.to_f64();
            (delta - (delta + 0.5).floor()) * self.unit
        })
    }
}
