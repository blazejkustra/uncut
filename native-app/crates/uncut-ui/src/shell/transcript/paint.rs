//! A line of words, drawn as one element.

use gpui::{App, Bounds, Pixels, Point, SharedString, TextAlign, Window, fill, point, px, size};

use super::rows::{LINE, PAUSE};
use crate::theme::{self, faded};
use crate::timeline::paint::shaped;

const SIZE: f32 = 14.0;
const TIME: f32 = 11.0;
/// How far the ground of a word reaches over its edges.
const OVER: f32 = 2.5;

pub struct Mark {
    pub text: SharedString,
    pub x: f32,
    pub width: f32,
    pub is_picked: bool,
    /// The next word of the line is picked too.
    pub goes_on: bool,
    pub is_spoken: bool,
    pub is_filler: bool,
    pub may_be_filler: bool,
    /// The seconds after it, and whether they are long enough to go.
    pub pause: Option<(f64, bool)>,
}

pub struct Line(pub Vec<Mark>);

pub fn width_of(text: &SharedString, window: &Window) -> f32 {
    f32::from(shaped(text, SIZE, theme::REGULAR, theme::TEXT, window).width()).ceil()
}

fn ground(mark: &Mark, next: Option<&Mark>, at: Point<Pixels>, window: &mut Window) {
    let end = match next.filter(|_| mark.goes_on) {
        Some(next) => next.x - OVER,
        None => mark.x + mark.width + OVER,
    };
    let place = Bounds::new(
        at + point(px(mark.x - OVER), px(2.0)),
        size(px(end - mark.x + OVER), px(LINE - 4.0)),
    );
    let colour = match (mark.is_picked, mark.is_spoken) {
        (true, true) => faded(0x4a9eff, 0.55),
        (true, false) => faded(0x4a9eff, 0.32),
        (false, true) => faded(0xffffff, 0.16),
        (false, false) => return,
    };
    let radius = if mark.goes_on { 0.0 } else { 3.0 };
    window.paint_quad(fill(place, colour).corner_radii(px(radius)));
}

/// A line under words that fill a pause: full for those that go, faint for those that may stay.
fn underline(mark: &Mark, at: Point<Pixels>, window: &mut Window) {
    let alpha = match (mark.is_filler, mark.may_be_filler) {
        (true, _) => 0.9,
        (false, true) => 0.35,
        (false, false) => return,
    };
    let place = Bounds::new(
        at + point(px(mark.x), px(LINE - 4.0)),
        size(px(mark.width), px(1.0)),
    );
    let colour = gpui::Rgba {
        a: alpha,
        ..theme::WARNING
    };
    window.paint_quad(fill(place, colour));
}

fn pause(mark: &Mark, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let Some((seconds, is_long)) = mark.pause else {
        return;
    };
    let text = SharedString::from(format!("{seconds:.1} s"));
    let colour = if is_long {
        theme::TEXT_2
    } else {
        theme::TEXT_3
    };
    let line = shaped(&text, TIME, theme::REGULAR, colour, window);
    let from = mark.x + mark.width;
    let left = from + (PAUSE - f32::from(line.width())) / 2.0;
    if is_long {
        let place = Bounds::new(
            at + point(px(left - 4.0), px(4.0)),
            size(line.width() + px(8.0), px(LINE - 8.0)),
        );
        window.paint_quad(fill(place, theme::RAISED).corner_radii(px(4.0)));
    }
    let origin = at + point(px(left), px(5.0));
    line.paint(origin, px(14.0), TextAlign::Left, None, window, cx)
        .ok();
}

pub fn paint(line: &Line, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let marks = &line.0;
    for (index, mark) in marks.iter().enumerate() {
        ground(mark, marks.get(index + 1), at, window);
    }
    for mark in marks {
        underline(mark, at, window);
        let colour = match (mark.is_spoken, mark.is_filler) {
            (true, _) => theme::WHITE,
            (false, true) => theme::TEXT_2,
            (false, false) => theme::TEXT,
        };
        let text = shaped(&mark.text, SIZE, theme::REGULAR, colour, window);
        let origin = at + point(px(mark.x), px(0.0));
        text.paint(origin, px(LINE), TextAlign::Left, None, window, cx)
            .ok();
        pause(mark, at, window, cx);
    }
}
