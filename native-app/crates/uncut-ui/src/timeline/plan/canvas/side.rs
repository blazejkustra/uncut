//! The sides of the canvas, before and after.

use uncut_core::clip_box::Rect;
use uncut_core::text::safe_margin;
use uncut_model::{Canvas, Theme};

#[derive(Clone, Copy)]
pub(super) struct Side {
    pub from: f64,
    pub to: f64,
    margins: (f64, f64),
}

impl Side {
    pub fn share(self) -> f64 {
        self.to / self.from
    }

    pub fn is_filled_by(self, length: f64) -> bool {
        length >= self.from - 1.0
    }

    pub fn holds(self, at: f64, length: f64) -> bool {
        at >= -1.0 && at + length <= self.from + 1.0
    }

    /// Where the free part starts and ends now.
    pub fn free(self) -> (f64, f64) {
        (self.margins.1, self.to - self.margins.1)
    }

    /// Where the free part starts and ends now, for what lies here: within the margins if it was,
    /// else up to the edges.
    fn room(self, at: f64, length: f64) -> Option<(f64, f64)> {
        let margin = self.margins.0;
        let is_in = |start: f64, end: f64| at >= start - 1.0 && at + length <= end + 1.0;
        if is_in(margin, self.from - margin) {
            return Some(self.free());
        }
        self.holds(at, length).then_some((0.0, self.to))
    }

    /// The most a box can grow and still be where it was: in the picture.
    pub fn most(self, at: f64, length: f64) -> f64 {
        let (start, end) = self.room(at, length).unwrap_or((0.0, self.to));
        (end - start) / length.max(1.0)
    }

    /// The middle keeps its share of the side. What was in the picture stays in it, and what waited
    /// outside still does.
    pub fn place(self, at: f64, length: f64, now: f64) -> f64 {
        if at + length <= 1.0 {
            return (at + length) * self.share() - now;
        }
        if at >= self.from - 1.0 {
            return self.to + (at - self.from) * self.share();
        }
        let place = (at + length / 2.0) * self.share() - now / 2.0;
        let room = self.room(at, length);
        room.map_or(place, |(start, end)| place.min(end - now).max(start))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Change {
    pub across: Side,
    pub down: Side,
}

impl Change {
    pub fn new(from: &Canvas, to: &Canvas, theme: Option<&Theme>) -> Self {
        let margins = (safe_margin(from, theme), safe_margin(to, theme));
        let side = |from, to| Side { from, to, margins };
        Self {
            across: side(from.width, to.width),
            down: side(from.height, to.height),
        }
    }

    pub fn from(self) -> (f64, f64) {
        (self.across.from, self.down.from)
    }

    pub fn to(self) -> (f64, f64) {
        (self.across.to, self.down.to)
    }

    /// Of the shorter sides, so that everything is as easy to read as before.
    pub fn sizes(self) -> f64 {
        self.across.to.min(self.down.to) / self.across.from.min(self.down.from)
    }

    pub fn smallest(self) -> f64 {
        self.across.share().min(self.down.share())
    }

    /// How much a box grows: with the shorter side, as far as it has room.
    pub fn growth(self, area: &Rect) -> f64 {
        let across = self.across.most(area.x, area.w);
        let down = self.down.most(area.y, area.h);
        self.sizes().min(across).min(down)
    }

    pub fn grown(self, area: &Rect, by: f64) -> Rect {
        let (w, h) = (area.w * by, area.h * by);
        Rect {
            x: self.across.place(area.x, area.w, w),
            y: self.down.place(area.y, area.h, h),
            w,
            h,
        }
    }
}
