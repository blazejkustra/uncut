//! A layer whose box is turned: drawn upright into a room of its own, then laid down turned.

use uncut_core::clip_box::{self, ClipBox};
use uncut_scene::kurbo::{Affine, Rect, Vec2};
use uncut_scene::{Homography, turn};

use crate::ground::{Ground, reaches_beyond};
use crate::painter::{Region, region, seen_through};
use crate::passes::Before;
use crate::workshop::Workshop;
use crate::{Content, Layer};

/// Room for soft edges, and so that no box fills the room as an untouched clip fills the canvas.
const MARGIN: f64 = 2.0;

pub(crate) struct Turned {
    /// The layer upright, in the pixels of the room.
    pub layer: Layer,
    pub room: Ground,
    corner: (f64, f64),
    turn: Affine,
}

impl Turned {
    /// None for a layer that lies straight, or whose own drawing turns with it.
    pub fn of(shop: &mut Workshop, layer: &Layer, ground: &Ground) -> Option<Self> {
        let clip_box = layer.clip_box.as_ref()?;
        let degrees = layer.motion.rotate.filter(|degrees| *degrees != 0.0)?;
        if matches!(layer.content, Content::Nodes(_)) && reaches_beyond(&layer.content, clip_box) {
            return None;
        }
        let area = clip_box.area;
        let area = Rect::new(area.x, area.y, area.x + area.w, area.y + area.h);
        let area = ground.place().transform_rect_bbox(area);
        let middle = area.center().to_vec2();
        let turn = Affine::translate(middle) * turn(degrees) * Affine::translate(-middle);
        let most = turn.inverse().transform_rect_bbox(ground.area());
        let flat = region(shop, area, most.inflate(MARGIN, MARGIN))?;
        let room = Ground {
            sheet: flat.sheet,
            scale: ground.scale,
            canvas: ground.canvas,
            before: Before::EMPTY,
            is_opaque: false,
        };
        let shift = Vec2::new(flat.corner.0 / room.scale.0, flat.corner.1 / room.scale.1);
        Some(Self {
            layer: upright(layer, clip_box, -shift),
            room,
            corner: flat.corner,
            turn,
        })
    }

    /// What was drawn in the room, as it lies on the canvas.
    pub fn finish(&self, shop: &mut Workshop, ground: &Ground) -> Option<Region> {
        let flat = Region {
            sheet: self.room.sheet.clone(),
            corner: self.corner,
        };
        let bounds = self.turn.transform_rect_bbox(flat.area());
        let seen = region(shop, bounds, ground.area())?;
        let [a, b, c, d, e, f] = (self.turn.inverse() * seen.to_canvas()).as_coeffs();
        let to_flat = Homography([[a, b, 0.0], [c, d, 0.0], [e, f, 1.0]]);
        seen_through(shop, &flat, &to_flat, &seen);
        Some(seen)
    }
}

fn upright(layer: &Layer, clip_box: &ClipBox, by: Vec2) -> Layer {
    let moved = |rect: clip_box::Rect| clip_box::Rect {
        x: rect.x + by.x,
        y: rect.y + by.y,
        ..rect
    };
    let mut upright = layer.clone();
    upright.clip_box = Some(ClipBox {
        area: moved(clip_box.area),
        content: moved(clip_box.content),
        ..*clip_box
    });
    upright.resting_area = layer.resting_area.map(moved);
    upright.motion.rotate = None;
    upright.motion.dx += by.x;
    upright.motion.dy += by.y;
    upright.cut.reveal = None;
    (upright.cut.shift_x, upright.cut.shift_y) = (0.0, 0.0);
    upright
}
