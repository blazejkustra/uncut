//! Letters as paths of short lines. Vello lets a line leave its curve by a quarter of a pixel, and
//! small letters whose bowls are cut that short lose light that large ones keep.

use std::collections::HashMap;
use std::sync::Arc;

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::OutlinePen;
use skrifa::raw::TableProvider as _;
use skrifa::{FontRef, GlyphId, MetadataProvider as _};
use smallvec::SmallVec;
use uncut_scene::kurbo::{self, Affine, BezPath, Diagonal2, Join, Stroke, StrokeOpts};
use uncut_scene::{CURVE_TOLERANCE, Run};

use super::SMOOTH;

const MOST_KEPT: usize = 4096;
const MITER_LIMIT: f64 = 4.0;

/// How the letters of a run are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pen {
    /// By how much they grow on each side, across and up.
    pub grown: Diagonal2,
    /// How wide a line along their edges is, for letters that aren't filled.
    pub stroke: Option<f64>,
    /// How many times as large they are seen.
    pub scale: f64,
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    font: (u64, u32),
    coords: SmallVec<[i16; 4]>,
    glyph: u32,
    size: u32,
    grown: [u64; 2],
    stroke: Option<u64>,
    fineness: i32,
}

/// The outlines of letters that were drawn before.
#[derive(Default)]
pub(super) struct Outlines(HashMap<Key, Option<Arc<BezPath>>>);

/// Whether the font has letters of several colours, which are more than one outline.
pub(super) fn has_colours(run: &Run) -> bool {
    font_of(run).is_some_and(|font| font.colr().is_ok())
}

fn font_of(run: &Run) -> Option<FontRef<'_>> {
    FontRef::from_index(run.font.data.as_ref(), run.font.index).ok()
}

impl Outlines {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Around the letter's place on the line, y going up. None for one that isn't in the font.
    pub fn of(&mut self, run: &Run, glyph: u32, pen: &Pen) -> Option<Arc<BezPath>> {
        let fineness = libm::log2(pen.scale.max(1e-3)).ceil() as i32;
        let key = Key {
            font: (run.font.data.id(), run.font.index),
            coords: SmallVec::from_slice(&run.coords),
            glyph,
            size: run.size.to_bits(),
            grown: [pen.grown.xx.to_bits(), pen.grown.yy.to_bits()],
            stroke: pen.stroke.map(f64::to_bits),
            fineness,
        };
        if self.0.len() >= MOST_KEPT && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let flatness = SMOOTH / libm::exp2(f64::from(fineness));
        self.0
            .entry(key)
            .or_insert_with(|| outline(run, glyph, pen, flatness).map(Arc::new))
            .clone()
    }
}

fn outline(run: &Run, glyph: u32, pen: &Pen, flatness: f64) -> Option<BezPath> {
    let font = font_of(run)?;
    let units = f32::from(font.head().ok()?.units_per_em());
    let coords: Vec<_> = run
        .coords
        .iter()
        .map(|coord| NormalizedCoord::from_bits(*coord))
        .collect();
    let settings = (Size::new(units), LocationRef::new(&coords));
    let mut drawn = Lines(BezPath::new());
    let outlines = font.outline_glyphs();
    outlines
        .get(GlyphId::new(glyph))?
        .draw(settings, &mut drawn)
        .ok()?;
    let to_size = f64::from(run.size / units);
    let mut path = drawn.0;
    if pen.grown != Diagonal2::new(0.0, 0.0) {
        let grown = Diagonal2::new(pen.grown.xx / to_size, pen.grown.yy / to_size);
        let tolerance = CURVE_TOLERANCE / to_size;
        path = kurbo::expand_path(&path, grown, Join::Miter, MITER_LIMIT, tolerance);
    }
    path.apply_affine(Affine::scale(to_size));
    if let Some(width) = pen.stroke {
        let line = Stroke::new(width)
            .with_join(Join::Miter)
            .with_miter_limit(MITER_LIMIT);
        path = kurbo::stroke(&path, &line, &StrokeOpts::default(), flatness);
    }
    let mut lines = BezPath::new();
    kurbo::flatten(&path, flatness, |line| lines.push(line));
    Some(lines)
}

struct Lines(BezPath);

impl OutlinePen for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to((cx, cy), (x, y));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.curve_to((ax, ay), (bx, by), (x, y));
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}
