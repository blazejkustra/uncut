//! How much of the media the strip shows: from the window with a little around it to all of it.

use crate::timeline::geometry::Scale;

/// It opens with this many times the window's length.
const OPEN: f64 = 20.0;
const LEAST_FRAMES: f64 = 10.0;
const MARGIN: f64 = 24.0;

/// The media and the window on it, in frames of the media.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub total: f64,
    pub start: f64,
    pub length: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StripLook {
    /// Frames of the media across the strip.
    pub visible: f64,
    scroll: f64,
    pub width: f64,
}

impl StripLook {
    pub fn open(span: Span, width: f64) -> Self {
        let mut look = Self {
            visible: 0.0,
            scroll: 0.0,
            width: width.max(1.0),
        };
        look.zoom(
            span,
            span.length * OPEN,
            span.start + span.length / 2.0,
            width / 2.0,
        );
        look
    }

    pub fn scale(&self) -> Scale {
        Scale {
            per_frame: self.width / self.visible,
            scroll: self.scroll,
        }
    }

    fn scrolled(&mut self, total: f64, scroll: f64) {
        let whole = total * self.width / self.visible;
        self.scroll = scroll.clamp(0.0, (whole - self.width).max(0.0));
    }

    /// Shows that many frames with `frame` at `x` points.
    pub fn zoom(&mut self, span: Span, visible: f64, frame: f64, x: f64) {
        let least = LEAST_FRAMES.max(span.length * 1.25).min(span.total);
        self.visible = visible.clamp(least, span.total);
        self.scrolled(span.total, frame * self.width / self.visible - x);
    }

    pub fn zoom_at(&mut self, span: Span, factor: f64, x: f64) {
        let frame = (self.scroll + x) * self.visible / self.width;
        self.zoom(span, self.visible * factor, frame, x);
    }

    pub fn zoom_window(&mut self, span: Span, factor: f64) {
        let middle = span.start + span.length / 2.0;
        let x = middle * self.width / self.visible - self.scroll;
        self.zoom(span, self.visible * factor, middle, x);
    }

    pub fn scroll_by(&mut self, span: Span, by: f64) {
        self.scrolled(span.total, self.scroll + by);
    }

    pub fn resize(&mut self, span: Span, width: f64) {
        let left = self.scroll * self.visible / self.width;
        self.width = width.max(1.0);
        self.scrolled(span.total, left * self.width / self.visible);
    }

    /// Scrolls just as far as the window needs to be seen.
    pub fn follow(&mut self, span: Span) {
        let per_frame = self.width / self.visible;
        let (left, right) = (
            span.start * per_frame,
            (span.start + span.length) * per_frame,
        );
        let fits = right - left <= self.width - 2.0 * MARGIN;
        if !fits || left < self.scroll + MARGIN {
            self.scrolled(span.total, left - MARGIN);
        } else if right > self.scroll + self.width - MARGIN {
            self.scrolled(span.total, right - self.width + MARGIN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPAN: Span = Span {
        total: 10_000.0,
        start: 5_000.0,
        length: 50.0,
    };

    #[test]
    fn it_opens_at_twenty_windows_around_the_window() {
        let look = StripLook::open(SPAN, 800.0);
        assert_eq!(look.visible, 1000.0);
        assert_eq!(look.scale().x(5_025.0), 400.0);
    }

    #[test]
    fn a_short_media_shows_whole() {
        let short = Span {
            total: 300.0,
            ..SPAN
        };
        let look = StripLook::open(
            Span {
                start: 10.0,
                ..short
            },
            600.0,
        );
        assert_eq!((look.visible, look.scale().scroll), (300.0, 0.0));
    }

    #[test]
    fn a_zoom_keeps_the_frame_under_the_pointer() {
        let mut look = StripLook::open(SPAN, 800.0);
        let before = look.scale().frame(200.0);
        look.zoom_at(SPAN, 0.5, 200.0);
        assert!((look.scale().frame(200.0) - before).abs() < 1e-6);
        look.zoom_at(SPAN, 0.001, 200.0);
        assert_eq!(look.visible, 62.5);
        look.zoom_at(SPAN, 1e9, 200.0);
        assert_eq!((look.visible, look.scale().scroll), (10_000.0, 0.0));
    }

    #[test]
    fn the_window_stays_in_sight() {
        let mut look = StripLook::open(SPAN, 800.0);
        let moved = Span {
            start: 9_000.0,
            ..SPAN
        };
        look.follow(moved);
        assert!((look.scale().x(9_050.0) - 776.0).abs() < 0.01);
        let still = look;
        look.follow(moved);
        assert_eq!(look, still);
    }
}
