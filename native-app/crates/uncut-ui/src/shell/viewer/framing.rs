//! How the picture lies in the viewer: fitted, or at a size of its own and moved about.

use std::cell::Cell;
use std::rc::Rc;

use crate::host::Rect;

/// Where the picture is in the window.
pub type PictureArea = Rc<Cell<Option<Rect>>>;

/// Points of the screen per canvas pixel.
const ZOOMS: (f64, f64) = (0.05, 8.0);
/// Points of the picture that stay in sight however far it is moved.
const KEPT: f64 = 48.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Framing {
    /// Screen pixels per canvas pixel. None fits the picture into the viewer.
    pub zoom: Option<f64>,
    /// From the middle of the viewer to that of the picture, in points.
    pub pan: (f64, f64),
    /// Lines for the thirds and for the edge that titles keep free.
    pub has_guides: bool,
}

/// What the picture is shown in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Of the viewer, in points.
    pub size: (f64, f64),
    pub canvas: (f64, f64),
    pub inset: f64,
    /// Screen pixels per point.
    pub density: f64,
}

impl Room {
    fn fit(&self) -> f64 {
        let across = (self.size.0 - 2.0 * self.inset).max(1.0) / self.canvas.0;
        let down = (self.size.1 - 2.0 * self.inset).max(1.0) / self.canvas.1;
        across.min(down)
    }
}

impl Framing {
    pub fn with_guides(self, has_guides: bool) -> Self {
        Self { has_guides, ..self }
    }

    pub fn zoomed(self, zoom: Option<f64>) -> Self {
        Self {
            zoom,
            pan: (0.0, 0.0),
            ..self
        }
    }

    /// Points per canvas pixel.
    fn factor(&self, room: &Room) -> f64 {
        self.zoom.map_or(room.fit(), |zoom| zoom / room.density)
    }

    fn pan_in(&self, room: &Room) -> (f64, f64) {
        let factor = self.factor(room);
        let limit = |pan: f64, canvas: f64, size: f64| {
            let most = ((canvas * factor + size) / 2.0 - KEPT).max(0.0);
            pan.clamp(-most, most)
        };
        match self.zoom {
            None => (0.0, 0.0),
            Some(_) => (
                limit(self.pan.0, room.canvas.0, room.size.0),
                limit(self.pan.1, room.canvas.1, room.size.1),
            ),
        }
    }

    /// Where the picture is in the viewer.
    pub fn picture(&self, room: &Room) -> Rect {
        let factor = self.factor(room);
        let (w, h) = (room.canvas.0 * factor, room.canvas.1 * factor);
        let pan = self.pan_in(room);
        Rect {
            x: (room.size.0 - w) / 2.0 + pan.0,
            y: (room.size.1 - h) / 2.0 + pan.1,
            w,
            h,
        }
    }

    pub fn moved(self, room: &Room, (across, down): (f64, f64)) -> Self {
        let from = self.pan_in(room);
        let moved = Self {
            zoom: Some(self.factor(room) * room.density),
            pan: (from.0 + across, from.1 + down),
            ..self
        };
        Self {
            pan: moved.pan_in(room),
            ..moved
        }
    }

    /// Larger or smaller, with the point of the viewer under the pointer staying where it is.
    pub fn zoomed_at(self, room: &Room, by: f64, at: (f64, f64)) -> Self {
        let before = self.factor(room);
        let zoom = (before * by * room.density).clamp(ZOOMS.0, ZOOMS.1);
        let grown = zoom / room.density / before;
        let pan = self.pan_in(room);
        let from_middle = |at: f64, size: f64| at - size / 2.0;
        let kept = |at: f64, pan: f64| at - (at - pan) * grown;
        let zoomed = Self {
            zoom: Some(zoom),
            pan: (
                kept(from_middle(at.0, room.size.0), pan.0),
                kept(from_middle(at.1, room.size.1), pan.1),
            ),
            ..self
        };
        Self {
            pan: zoomed.pan_in(room),
            ..zoomed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        size: (800.0, 600.0),
        canvas: (1920.0, 1080.0),
        inset: 14.0,
        density: 2.0,
    };

    #[test]
    fn a_zoom_keeps_what_is_under_the_pointer() {
        let under = |framing: Framing, at: (f64, f64)| {
            let picture = framing.picture(&ROOM);
            let part = |at: f64, start: f64, length: f64| (at - start) / length;
            let across = part(at.0, picture.x, picture.w);
            (across, part(at.1, picture.y, picture.h))
        };
        let at = (300.0, 250.0);
        let fitted = Framing::default();
        let zoomed = fitted.zoomed_at(&ROOM, 3.0, at);
        let (before, after) = (under(fitted, at), under(zoomed, at));
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        assert!(zoomed.picture(&ROOM).w > 2.9 * fitted.picture(&ROOM).w);
    }

    #[test]
    fn the_picture_never_leaves_the_viewer() {
        let far = Framing::default()
            .zoomed(Some(1.0))
            .moved(&ROOM, (9000.0, -9000.0))
            .picture(&ROOM);
        assert_eq!(far.x, ROOM.size.0 - KEPT);
        assert_eq!(far.y + far.h, KEPT);
    }
}
