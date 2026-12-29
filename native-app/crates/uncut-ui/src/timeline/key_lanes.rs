//! The lanes of keys, painted under their track, and the marks of keys on the clips.

use gpui::{Bounds, ContentMask, PathBuilder, Pixels, Point, Window, fill, point, px, size};
use uncut_model::KeyEase;

use super::board::{Board, Clip};
use super::curves::{Axis, Curve, Knot, is_inside};
use super::geometry::{BARE_BELOW, CURVE_LANE, MARKS_ABOVE, Rows, Scale, clip_box};
use super::zooms::loose_marks;
use crate::parts::paint_diamonds;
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
        let clips = self.shown(lane, area);
        let ground = Bounds::new(origin, size(area.size.width, px(CURVE_LANE)));
        window.paint_layer(|window| {
            window.paint_quad(fill(ground, theme::PANEL));
            let line = Bounds::new(
                origin + point(px(0.0), px(CURVE_LANE - 1.0)),
                size(area.size.width, px(1.0)),
            );
            window.paint_quad(fill(line, theme::HAIRLINE));
            for clip in clips {
                let ground = self.ground(clip, origin);
                window.paint_quad(fill(ground, theme::LANE).corner_radii(theme::RADIUS_CLIP));
            }
        });
        let mut keyed = PathBuilder::stroke(px(1.5));
        let mut plain = PathBuilder::stroke(px(1.5));
        let mut marks = Knots::default();
        for clip in clips {
            let knots: Vec<Knot> = curve.knots(&clip.item).collect();
            let line = match knots.is_empty() {
                true => &mut plain,
                false => &mut keyed,
            };
            self.trace(curve, clip, &knots, origin, line, &mut marks);
        }
        let mask = ContentMask {
            bounds: ground.intersect(&area),
        };
        window.with_content_mask(Some(mask), |window| {
            for (line, colour) in [(plain, theme::CONTROL_OUTLINE), (keyed, theme::ACCENT)] {
                if let Ok(line) = line.build() {
                    window.paint_path(line, colour);
                }
            }
        });
        marks.paint(window);
    }

    fn ground(&self, clip: &Clip, origin: Point<Pixels>) -> Bounds<Pixels> {
        let place = clip_box((0.0, CURVE_LANE), &self.scale, clip.start, clip.duration);
        Bounds::new(
            origin + point(px(place.x), px(3.0)),
            size(px(place.w), px(CURVE_LANE - 7.0)),
        )
    }

    fn trace(
        &self,
        curve: Curve,
        clip: &Clip,
        knots: &[Knot],
        origin: Point<Pixels>,
        line: &mut PathBuilder,
        marks: &mut Knots,
    ) {
        let as_kept = self.kept.clip(clip.id()).unwrap_or(clip);
        let axis = Axis::new(curve, self.kept, as_kept);
        let at = |local: f64, value: f64| {
            origin + point(px(self.scale.x(clip.start + local)), px(axis.y(value)))
        };
        for (index, frame) in self.samples(clip, knots).into_iter().enumerate() {
            let place = at(frame, curve.now(self.board, clip, frame));
            match index {
                0 => line.move_to(place),
                _ => line.line_to(place),
            }
        }
        for knot in knots.iter().filter(|knot| is_inside(clip, knot)) {
            let place = at(knot.frame, knot.value);
            let is_picked = self.picked.is_some_and(|picked| {
                picked.item == clip.id() && picked.curve == curve && picked.frame == knot.frame
            });
            if is_picked {
                marks.picked.push(place);
            }
            if self.lit != Some(clip.start + knot.frame) {
                marks.hollow.push(place);
            }
            marks.all.push(place);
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
        let (mut lit, mut others) = (Vec::new(), Vec::new());
        for clip in self.shown(lane, area) {
            let place = clip_box(row, &self.scale, clip.start, clip.duration);
            if place.w < BARE_BELOW {
                continue;
            }
            for frame in loose_marks(self.board, clip) {
                let x = self.scale.x(clip.start + frame);
                let x = x.clamp(place.x + 5.0, place.x + place.w - 5.0);
                let middle = area.origin + point(px(x), px(place.y + place.h - MARKS_ABOVE));
                match self.lit == Some(clip.start + frame) {
                    true => lit.push(middle),
                    false => others.push(middle),
                }
            }
        }
        for (middles, colour) in [(others, theme::WHITE), (lit, theme::ACCENT)] {
            paint_diamonds(&middles, 4.0, theme::faded(0x000000, 0.55), window);
            paint_diamonds(&middles, 2.75, colour, window);
        }
    }
}

/// Where the keys of a lane are.
#[derive(Default)]
struct Knots {
    all: Vec<Point<Pixels>>,
    /// Those away from the playhead.
    hollow: Vec<Point<Pixels>>,
    picked: Vec<Point<Pixels>>,
}

impl Knots {
    fn paint(&self, window: &mut Window) {
        paint_diamonds(&self.picked, 8.0, theme::WHITE, window);
        paint_diamonds(&self.picked, 6.5, theme::LANE, window);
        paint_diamonds(&self.all, 5.0, theme::ACCENT, window);
        paint_diamonds(&self.hollow, 3.25, theme::LANE, window);
    }
}
