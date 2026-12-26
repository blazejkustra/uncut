//! The lanes of keys, painted under their track, and the marks of keys on the clips.

use gpui::{Bounds, ContentMask, PathBuilder, Pixels, Point, Rgba, Window, fill, point, px, size};
use uncut_model::KeyEase;

use super::board::{Board, Clip};
use super::curves::{Axis, Curve, Knot, is_inside};
use super::geometry::{BARE_BELOW, CURVE_LANE, MARKS_ABOVE, Rows, Scale, clip_box, marks_of};
use crate::parts::{Keyed, paint_diamond};
use crate::stage::PickedKey;
use crate::theme;

/// Points between two samples of a curve that isn't straight.
const SAMPLE: f32 = 3.0;

pub struct KeyLanes<'a> {
    /// As the project is kept: an axis stays still while a key is dragged.
    pub kept: &'a Board,
    pub board: &'a Board,
    pub rows: &'a Rows,
    pub scale: Scale,
    pub scroll_y: f32,
    pub picked: Option<&'a PickedKey>,
    /// The playhead's frame when a key is there.
    pub lit: Option<f64>,
}

impl KeyLanes<'_> {
    pub fn paint(&self, area: Bounds<Pixels>, window: &mut Window) {
        for lane in 0..self.board.lanes.len() {
            for (row, curve) in self.rows.curves(lane).iter().enumerate() {
                let top = self.rows.curve_row(lane, row).0 - self.scroll_y;
                let is_seen = top <= f32::from(area.size.height) && top + CURVE_LANE >= 0.0;
                if is_seen {
                    self.paint_lane(lane, *curve, top, area, window);
                }
            }
            self.paint_marks(lane, area, window);
        }
    }

    fn shown(&self, lane: usize, area: Bounds<Pixels>) -> &[Clip] {
        let end = self.scale.frame(f32::from(area.size.width));
        self.board.lanes[lane].between(self.scale.frame(0.0), end)
    }

    fn paint_lane(
        &self,
        lane: usize,
        curve: Curve,
        top: f32,
        area: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let origin = area.origin + point(px(0.0), px(top));
        let ground = Bounds::new(origin, size(area.size.width, px(CURVE_LANE)));
        window.paint_layer(|window| {
            window.paint_quad(fill(ground, theme::PANEL));
            let line = Bounds::new(
                origin + point(px(0.0), px(CURVE_LANE - 1.0)),
                size(area.size.width, px(1.0)),
            );
            window.paint_quad(fill(line, theme::HAIRLINE));
        });
        for clip in self.shown(lane, area) {
            self.paint_curve(curve, clip, origin, area, window);
        }
    }

    fn paint_curve(
        &self,
        curve: Curve,
        clip: &Clip,
        origin: Point<Pixels>,
        area: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let place = clip_box((0.0, CURVE_LANE), &self.scale, clip.start, clip.duration);
        let ground = Bounds::new(
            origin + point(px(place.x), px(3.0)),
            size(px(place.w), px(CURVE_LANE - 7.0)),
        );
        window.paint_quad(fill(ground, theme::LANE).corner_radii(theme::RADIUS_CLIP));
        let as_kept = self.kept.clip(clip.id()).unwrap_or(clip);
        let axis = Axis::new(curve, self.kept, as_kept);
        let at = |local: f64, value: f64| {
            origin + point(px(self.scale.x(clip.start + local)), px(axis.y(value)))
        };
        let knots: Vec<Knot> = curve.knots(&clip.item).collect();
        let frames = self.samples(clip, &knots);
        let mut line = PathBuilder::stroke(px(1.5));
        for (index, frame) in frames.iter().enumerate() {
            let place = at(*frame, curve.now(self.board, clip, *frame));
            match index {
                0 => line.move_to(place),
                _ => line.line_to(place),
            }
        }
        let colour = match knots.is_empty() {
            true => theme::CONTROL_OUTLINE,
            false => theme::ACCENT,
        };
        let mask = ContentMask {
            bounds: ground.intersect(&area),
        };
        window.with_content_mask(Some(mask), |window| {
            if let Ok(line) = line.build() {
                window.paint_path(line, colour);
            }
        });
        for knot in knots.iter().filter(|knot| is_inside(clip, knot)) {
            let is_picked = self.picked.is_some_and(|picked| {
                picked.item == clip.id() && picked.curve == curve && picked.frame == knot.frame
            });
            let is_here = self.lit == Some(clip.start + knot.frame);
            paint_knot(at(knot.frame, knot.value), is_here, is_picked, window);
        }
    }

    /// The frames a curve is drawn through: its ends, its keys, and more where it bends.
    fn samples(&self, clip: &Clip, knots: &[Knot]) -> Vec<f64> {
        let step = f64::from(SAMPLE) / self.scale.per_frame;
        let mut frames = vec![0.0];
        for (index, knot) in knots.iter().enumerate() {
            frames.push(knot.frame);
            let Some(next) = knots.get(index + 1) else {
                continue;
            };
            if knot.ease == KeyEase::Linear {
                continue;
            }
            let count = ((next.frame - knot.frame) / step).ceil().min(400.0);
            let between = (1..count as usize)
                .map(|part| knot.frame + (next.frame - knot.frame) * part as f64 / count);
            frames.extend(between);
        }
        frames.push(clip.duration);
        frames.retain(|frame| (0.0..=clip.duration).contains(frame));
        frames
    }

    fn paint_marks(&self, lane: usize, area: Bounds<Pixels>, window: &mut Window) {
        let (top, height) = self.rows.get(lane);
        let row = (top - self.scroll_y, height);
        if row.0 > f32::from(area.size.height) || row.0 + height < 0.0 {
            return;
        }
        for clip in self.shown(lane, area) {
            let place = clip_box(row, &self.scale, clip.start, clip.duration);
            if place.w < BARE_BELOW {
                continue;
            }
            for frame in marks_of(clip) {
                let x = self.scale.x(clip.start + frame);
                let x = x.clamp(place.x + 5.0, place.x + place.w - 5.0);
                let middle = area.origin + point(px(x), px(place.y + place.h - MARKS_ABOVE));
                let is_here = self.lit == Some(clip.start + frame);
                let colour = if is_here { theme::ACCENT } else { theme::WHITE };
                paint_diamond(
                    middle,
                    4.0,
                    Keyed::Here,
                    theme::faded(0x000000, 0.55),
                    window,
                );
                paint_diamond(middle, 2.75, Keyed::Here, colour, window);
            }
        }
    }
}

fn paint_knot(middle: Point<Pixels>, is_here: bool, is_picked: bool, window: &mut Window) {
    let filled = |half: f32, colour: Rgba, window: &mut Window| {
        paint_diamond(middle, half, Keyed::Here, colour, window);
    };
    if is_picked {
        filled(8.0, theme::WHITE, window);
        filled(6.5, theme::LANE, window);
    }
    filled(5.0, theme::ACCENT, window);
    if !is_here {
        filled(3.25, theme::LANE, window);
    }
}
