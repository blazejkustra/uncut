//! The canvas as a texture, where a layer lies on it, and how it gets there.

use bytemuck::{Pod, Zeroable};
use uncut_core::clip_box::{self, ClipBox};
use uncut_model::Fit;
use uncut_scene::kurbo::{Affine, Rect, Size, Vec2};

use crate::cover::Cover;
use crate::painter::Region;
use crate::passes::{Area, Before, Blend, Draw, Program};
use crate::textures::{Sheet, WORKING, stepped};
use crate::workshop::Workshop;
use crate::{Content, Layer};

/// Canvas pixels between two sides that are the same.
const SAME_SIZE: f64 = 1e-6;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayValues {
    cover: Cover,
    colour: [f32; 4],
    corner: [f32; 2],
    weight: f32,
    rest: f32,
}

/// The canvas as it is drawn, and how large.
pub(crate) struct Ground {
    pub sheet: Sheet,
    /// From canvas pixels to its own.
    pub scale: (f64, f64),
    pub canvas: (u32, u32),
    /// What the next draw finds in it.
    pub before: Before,
    /// Whether something shows everywhere. An export may have a clear background.
    pub is_opaque: bool,
}

impl Ground {
    pub fn area(&self) -> Rect {
        let (width, height) = self.sheet.size;
        Rect::new(0.0, 0.0, width.into(), height.into())
    }

    pub fn place(&self) -> Affine {
        Affine::scale_non_uniform(self.scale.0, self.scale.1)
    }

    /// The same after a transition moved and zoomed the canvas of what has no box of its own, onto
    /// whole pixels like a box. A box was moved before.
    pub fn place_moved_by(&self, layer: &Layer) -> Affine {
        let (cut, canvas) = (
            &layer.cut,
            Vec2::new(self.canvas.0.into(), self.canvas.1.into()),
        );
        let is_moved = (cut.shift_x, cut.shift_y, cut.zoom) != (0.0, 0.0, 1.0);
        if layer.clip_box.is_some() || !is_moved {
            return self.place();
        }
        let corner = canvas * (1.0 - cut.zoom) / 2.0 + Vec2::new(cut.shift_x, cut.shift_y);
        let onto_whole = |place: f64, scale: f64| round(place * scale);
        let across = onto_whole(canvas.x * cut.zoom, self.scale.0) / canvas.x;
        let down = onto_whole(canvas.y * cut.zoom, self.scale.1) / canvas.y;
        Affine::translate((
            onto_whole(corner.x, self.scale.0),
            onto_whole(corner.y, self.scale.1),
        )) * Affine::scale_non_uniform(across, down)
    }

    /// Whether this is the box of a clip that nobody gave one.
    fn is_filled_by(&self, clip_box: &ClipBox) -> bool {
        let area = clip_box.area;
        (area.x, area.y) == (0.0, 0.0)
            && (area.w, area.h) == (self.canvas.0.into(), self.canvas.1.into())
            && clip_box.fit == Fit::Contain
            && clip_box.scale == 1.0
            && clip_box.radius == 0.0
    }

    /// The canvas as a transition moves it, for a clip that reaches beyond it: the other clip of the
    /// cut comes right after its edge.
    pub fn moved_canvas(&self, layer: &Layer) -> Option<Rect> {
        let cut = &layer.cut;
        let grown = layer.clip_box.map_or(1.0, |clip_box| clip_box.grown);
        if grown <= 1.0 || (cut.shift_x, cut.shift_y) == (0.0, 0.0) {
            return None;
        }
        let shift = Vec2::new(
            round(cut.shift_x * self.scale.0),
            round(cut.shift_y * self.scale.1),
        );
        Some(self.area() + shift)
    }

    fn rect(&self, rect: clip_box::Rect) -> Rect {
        let rect = Rect::new(rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
        self.place().transform_rect_bbox(rect)
    }

    /// Itself, to draw on.
    pub fn as_region(&self) -> Region {
        Region {
            sheet: self.sheet.clone(),
            corner: (0.0, 0.0),
        }
    }

    /// Makes sure that the background is there, also when nothing was drawn on it.
    pub fn begin(&mut self, shop: &mut Workshop) {
        if self.before != Before::Keep {
            let nothing = Cover::of(Rect::ZERO, 0.0);
            let area = whole(&self.sheet);
            solid(shop, self, nothing, [0.0; 4], area);
        }
    }

    /// A copy of these pixels as they are now.
    pub fn copy(&mut self, shop: &mut Workshop, [x, y, width, height]: Area) -> Region {
        self.begin(shop);
        let copy = Region {
            sheet: shop.lend((stepped(width), stepped(height))),
            corner: (x.into(), y.into()),
        };
        let cover = Cover::of(copy.area(), 1.0);
        let onto = (Before::EMPTY, Blend::Replace);
        lay_into(shop, &copy, &self.as_region(), cover, onto);
        copy
    }
}

/// Where a layer shows on the canvas texture, and how strongly.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown {
    pub seen: Rect,
    /// The box whose corners are round.
    pub frame: Rect,
    pub content: Rect,
    pub radius: f64,
    pub opacity: f64,
}

impl Shown {
    pub fn of(layer: &Layer, ground: &Ground, opacity: f64) -> Self {
        let Some(clip_box) = &layer.clip_box else {
            let area = ground.area();
            return Self {
                seen: area,
                frame: area,
                content: area,
                radius: 0.0,
                opacity,
            };
        };
        if matches!(layer.content, Content::Footage) {
            if ground.is_filled_by(clip_box) {
                return Self::on_even_sides(ground.rect(clip_box.content), ground.area(), opacity);
            }
            let rest = layer.resting_area.unwrap_or(clip_box.area);
            let shown = Self::on_whole_pixels(clip_box, rest, ground.scale, opacity);
            let shown = if layer.cut.zoom == 1.0 {
                shown
            } else {
                shown.in_the_middle()
            };
            let canvas = ground.moved_canvas(layer);
            return Self {
                seen: canvas.map_or(shown.seen, |canvas| shown.seen.intersect(canvas)),
                ..shown
            };
        }
        let frame = ground.rect(clip_box.area);
        let content = ground.rect(clip_box.content);
        if reaches_beyond(&layer.content, clip_box) {
            let area = ground.area();
            return Self {
                seen: area,
                frame: area,
                content,
                radius: 0.0,
                opacity,
            };
        }
        Self {
            seen: frame,
            frame,
            content,
            radius: clip_box.radius * ground.scale.0,
            opacity,
        }
    }

    /// A picture without a box of its own is an even number of pixels wide and high, like the video
    /// it is exported to, and lies in the middle.
    fn on_even_sides(picture: Rect, canvas: Rect, opacity: f64) -> Self {
        let even = |side: f64, most: f64| (round(side / 2.0) * 2.0).clamp(1.0, most);
        let size = Size::new(
            even(picture.width(), canvas.width()),
            even(picture.height(), canvas.height()),
        );
        let corner = (
            ((canvas.width() - size.width) / 2.0).floor(),
            ((canvas.height() - size.height) / 2.0).floor(),
        );
        let content = Rect::from_origin_size(corner, size);
        Self {
            seen: content,
            frame: canvas,
            content,
            radius: 0.0,
            opacity,
        }
    }

    /// Footage begins and ends between pixels. Each edge is rounded on its own where the box rests,
    /// so boxes that share an edge meet, and a box that moves keeps its size.
    fn on_whole_pixels(
        clip_box: &ClipBox,
        rest: clip_box::Rect,
        (across, down): (f64, f64),
        opacity: f64,
    ) -> Self {
        let (area, content) = (clip_box.area, clip_box.content);
        let resting = Rect::new(rest.x, rest.y, rest.x + rest.w, rest.y + rest.h);
        let resting = rounded(Affine::scale_non_uniform(across, down).transform_rect_bbox(resting));
        let picture = Rect::from_origin_size(
            (content.x - area.x + rest.x, content.y - area.y + rest.y),
            (content.w, content.h),
        );
        let picture = rounded(Affine::scale_non_uniform(across, down).transform_rect_bbox(picture));
        let moved = Vec2::new(
            round(area.x * across) - resting.x0,
            round(area.y * down) - resting.y0,
        );
        let (frame, content) = (resting + moved, picture + moved);
        let radius = round(clip_box.radius * across.min(down));
        Self {
            seen: frame.intersect(content),
            frame,
            content,
            radius: radius.min((frame.width().min(frame.height()) / 2.0).floor()),
            opacity,
        }
    }

    /// The picture in the middle of its box, or half a pixel to the left of it and above it.
    fn in_the_middle(self) -> Self {
        let (frame, size) = (self.frame, self.content.size());
        let corner = (
            frame.x0 + ((frame.width() - size.width) / 2.0).floor(),
            frame.y0 + ((frame.height() - size.height) / 2.0).floor(),
        );
        let content = Rect::from_origin_size(corner, size);
        Self {
            seen: frame.intersect(content),
            content,
            ..self
        }
    }

    pub fn cover(&self) -> Cover {
        Cover::of(self.seen, self.opacity).with_corners(self.frame, self.radius)
    }
}

/// A drawing that was laid out in the box itself may draw past it, as the shadow of a component does.
/// One that was placed in it like a picture is cut off at the box.
pub(crate) fn reaches_beyond(content: &Content, clip_box: &ClipBox) -> bool {
    let Content::Nodes(lists) = content else {
        return false;
    };
    let area = clip_box.area;
    let is_laid_out_in_it = lists.first().is_some_and(|list| {
        let [width, height] = list.frame.size;
        (width - area.w).abs() < SAME_SIZE && (height - area.h).abs() < SAME_SIZE
    });
    is_laid_out_in_it && clip_box.radius == 0.0
}

/// To whole pixels, halves upwards, and at least one pixel wide and high.
fn rounded(rect: Rect) -> Rect {
    let (left, top) = (round(rect.x0), round(rect.y0));
    let right = round(rect.x1).max(left + 1.0);
    let bottom = round(rect.y1).max(top + 1.0);
    Rect::new(left, top, right, bottom)
}

pub(crate) fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

pub(crate) fn whole(sheet: &Sheet) -> Area {
    [0, 0, sheet.size.0, sheet.size.1]
}

/// The pixels that a rectangle touches.
pub(crate) fn pixels_of(rect: Rect, most: Rect) -> Option<Area> {
    let seen = rect.intersect(most);
    if seen.width() <= 0.0 || seen.height() <= 0.0 {
        return None;
    }
    let (x, y) = (seen.x0.floor() as u32, seen.y0.floor() as u32);
    let (right, bottom) = (seen.x1.ceil() as u32, seen.y1.ceil() as u32);
    Some([x, y, right - x, bottom - y])
}

pub(crate) fn solid(
    shop: &mut Workshop,
    ground: &mut Ground,
    cover: Cover,
    colour: [f32; 4],
    area: Area,
) {
    let values = LayValues {
        cover,
        colour,
        ..LayValues::zeroed()
    };
    shop.draw(&Draw {
        program: Program::Solid,
        values: &values,
        pictures: &[],
        volume: None,
        to: &ground.sheet.view,
        format: WORKING,
        area,
        before: ground.before,
        blend: Blend::Over,
    });
    ground.before = Before::Keep;
}

pub(crate) fn lay_region(shop: &mut Workshop, ground: &mut Ground, region: &Region, cover: Cover) {
    if lay_into(
        shop,
        &ground.as_region(),
        region,
        cover,
        (ground.before, Blend::Over),
    ) {
        ground.before = Before::Keep;
    }
}

/// Whether the two touch.
pub(crate) fn lay_into(
    shop: &mut Workshop,
    to: &Region,
    region: &Region,
    cover: Cover,
    (before, blend): (Before, Blend),
) -> bool {
    let corner = Vec2::new(to.corner.0, to.corner.1);
    let Some(area) = pixels_of(region.area() - corner, to.area() - corner) else {
        return false;
    };
    let values = LayValues {
        cover: cover.starting_at(to.corner),
        corner: [region.corner.0 as f32, region.corner.1 as f32],
        weight: 1.0,
        ..LayValues::zeroed()
    };
    shop.draw(&Draw {
        program: Program::Lay,
        values: &values,
        pictures: &[&region.sheet.view],
        volume: None,
        to: &to.sheet.view,
        format: WORKING,
        area,
        before,
        blend,
    });
    true
}
