//! A box with solids in it, and the flat drawings on their surfaces.

use uncut_scene::SpaceDrawing;
use uncut_scene::kurbo::Affine;

use super::region::{Region, region};
use super::{Canvas, Lookup, Painter};
use crate::RenderError;
use crate::space::{Sight, Stage};
use crate::textures::Sheet;
use crate::workshop::Workshop;

/// How many of its own pixels a map has for each pixel it is seen in.
const FINER: f64 = 1.4;
const LONGEST_MAP: f64 = 4096.0;
/// Maps grow in steps of a quarter of an octave, so that a camera that moves needs few textures.
const STEPS: f64 = 4.0;

/// A space in a box of a size, whose pixels `place` leads to those of the list.
pub(super) struct Boxed<'a> {
    pub space: &'a SpaceDrawing,
    pub size: [f64; 2],
    pub place: Affine,
    pub opacity: f64,
}

impl Painter {
    pub(super) fn add_space(
        &mut self,
        shop: &mut Workshop,
        own: &Boxed,
        lookup: &Lookup,
        base: Affine,
        canvas: &mut Canvas,
    ) -> Result<(), RenderError> {
        let place = base * own.place;
        let seen = own.space.seen(own.size);
        let bounds = seen.map(|seen| place.transform_rect_bbox(seen));
        let Some(region) = bounds.and_then(|bounds| region(shop, bounds, canvas.area)) else {
            return Ok(());
        };
        let mut maps = Vec::with_capacity(own.space.maps.len());
        for index in 0..own.space.maps.len() {
            maps.push(self.map(shop, own, index, lookup, place)?);
        }
        let sight = Sight {
            space: own.space,
            size: own.size,
            place: region.to_canvas().inverse() * place,
            maps: &maps,
        };
        let device = &shop.gpu.device;
        let stage = self.stage.get_or_insert_with(|| Stage::new(device));
        stage.draw(shop, &sight, &region.sheet);
        self.lay_within(canvas, &region, own.size, place, own.opacity);
        Ok(())
    }

    /// The drawing on a surface, about as fine as it is seen.
    fn map(
        &mut self,
        shop: &mut Workshop,
        own: &Boxed,
        index: usize,
        lookup: &Lookup,
        place: Affine,
    ) -> Result<Sheet, RenderError> {
        let map = &own.space.maps[index];
        let growth = own.space.map_growth(index, own.size) * uncut_scene::scale_of(place);
        let longest = map.size[0].max(map.size[1]);
        let wanted = libm::exp2((libm::log2((growth * FINER).max(1e-3)) * STEPS).ceil() / STEPS);
        let scale = wanted.min(LONGEST_MAP / longest);
        let size = map.size.map(|side| (side * scale).ceil().max(1.0));
        let region = Region {
            sheet: shop.lend((size[0] as u32, size[1] as u32)),
            corner: (0.0, 0.0),
        };
        let base = Affine::scale_non_uniform(size[0] / map.size[0], size[1] / map.size[1]);
        self.paint_region(shop, &map.commands, lookup, base, &region)?;
        Ok(region.sheet)
    }
}
