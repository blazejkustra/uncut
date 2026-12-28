//! The zooms of a clip, each as one thing on it that moves, gets longer and goes away again.

use gpui::{App, Bounds, ContentMask, PathBuilder, Pixels, SharedString, Window, fill, point, px};
use uncut_core::keys::KeyProperty;
use uncut_core::plan::Zoom;
use uncut_model::Id;

use super::board::{Board, Clip};
use super::curves::Curve;
use super::drag::Note;
use super::geometry::{Box, FLAT_BELOW, Scale, Target, clip_box, marks_of};
use super::overlay::Overlay;
use super::paint::label;
use super::plan::{Plan, Planned, Snap, ZoomEdge};
use crate::number;
use crate::theme;

const HEIGHT: f32 = 15.0;
const FLAT: f32 = 10.0;
/// How far an edge reaches into a zoom.
const GRAB: f32 = 6.0;
/// The cross at the end of a wide one.
const CROSS: f32 = 16.0;
const CROSS_FROM: f32 = 56.0;
const NAME_FROM: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomPart {
    Body,
    Edge(ZoomEdge),
    Remove,
}

/// Where a zoom is on its clip, in points across the lanes.
struct Bar {
    place: Box,
    held: f32,
    until: f32,
    zoom: Zoom,
}

fn bars(board: &Board, clip: &Clip, place: &Box, scale: &Scale) -> Vec<Bar> {
    if clip.item.keys.is_none() {
        return Vec::new();
    }
    let h = if place.h < FLAT_BELOW { FLAT } else { HEIGHT };
    let (left, right) = (place.x + 1.0, place.x + place.w - 1.0);
    let x = |frame: f64| scale.x(clip.start + frame).clamp(left, right.max(left));
    let bar = |zoom: Zoom| {
        let (from, to) = (x(zoom.from), x(zoom.end()));
        Bar {
            place: Box {
                x: from,
                y: place.y + place.h - h,
                w: to - from - 1.0,
                h,
            },
            held: x(zoom.held),
            until: x(zoom.until),
            zoom,
        }
    };
    let zooms = board.desk().zooms(&clip.item).into_iter().map(bar);
    zooms.filter(|bar| bar.place.w >= 2.0).collect()
}

impl Bar {
    fn has_cross(&self) -> bool {
        self.place.w >= CROSS_FROM
    }

    fn part_at(&self, x: f32) -> Option<ZoomPart> {
        let (from, to) = (x - self.place.x, self.place.x + self.place.w - x);
        let reach = GRAB.min(self.place.w / 4.0);
        match () {
            () if from < 0.0 || to < 0.0 => None,
            () if from < reach => Some(ZoomPart::Edge(ZoomEdge::Start)),
            () if to < reach => Some(ZoomPart::Edge(ZoomEdge::End)),
            () if self.has_cross() && to < reach + CROSS => Some(ZoomPart::Remove),
            () => Some(ZoomPart::Body),
        }
    }
}

/// The zoom of a clip at a point, and what of it is there.
pub fn zoom_at(
    board: &Board,
    clip: &Clip,
    place: &Box,
    scale: &Scale,
    (x, y): (f32, f32),
) -> Option<(usize, ZoomPart)> {
    let bars = bars(board, clip, place, scale).into_iter().enumerate();
    let mut there = bars.filter(|(_, bar)| (bar.place.y..bar.place.y + bar.place.h).contains(&y));
    there.find_map(|(index, bar)| Some((index, bar.part_at(x)?)))
}

/// The frames of a clip's keys that no zoom stands for.
pub fn loose_marks(board: &Board, clip: &Clip) -> Vec<f64> {
    let mut frames = marks_of(clip);
    if clip.item.keys.is_none() || frames.is_empty() {
        return frames;
    }
    let zooms = board.desk().zooms(&clip.item);
    let is_of_zoom = |frame: f64| {
        let corners = zooms
            .iter()
            .flat_map(|it| [it.from, it.held, it.until, it.to]);
        corners.into_iter().any(|corner| corner == frame)
    };
    let others = Curve::of(&clip.item).into_iter().filter(|curve| {
        use KeyProperty::{Scale, X, Y};
        !matches!(curve, Curve::Key(X | Y | Scale))
    });
    let others: Vec<Curve> = others.collect();
    let has_other = |frame: f64| {
        let mut others = others.iter();
        others.any(|curve| curve.knot_at(&clip.item, frame).is_some())
    };
    frames.retain(|frame| !is_of_zoom(*frame) || has_other(*frame));
    frames
}

/// A zoom in the hand.
pub struct HeldZoom {
    pub id: Id,
    pub index: usize,
    pub part: ZoomPart,
    /// Where it started and ended, in frames of the timeline, and where its clip starts.
    span: (f64, f64),
    start: f64,
}

impl HeldZoom {
    pub fn new(clip: &Clip, zoom: &Zoom, index: usize, part: ZoomPart) -> Self {
        Self {
            id: clip.item.id.clone(),
            index,
            part,
            span: (clip.start + zoom.from, clip.start + zoom.end()),
            start: clip.start,
        }
    }

    pub fn plan(&self, board: &Board, by: f64, snap: Option<&Snap>) -> Planned {
        let (from, to) = (self.span.0 + by.round(), self.span.1 + by.round());
        let hit = snap.and_then(|snap| match self.part {
            ZoomPart::Edge(ZoomEdge::Start) => snap.nearest([from]),
            ZoomPart::Edge(ZoomEdge::End) => snap.nearest([to]),
            _ => snap.nearest([from, to]),
        });
        let shift = hit.map_or(0.0, |hit| hit.shift);
        let desk = board.desk();
        let (id, index) = (&self.id, self.index);
        let stretch = |edge, to: f64| desk.stretch_zoom(id, index, edge, to + shift - self.start);
        let plan = match self.part {
            ZoomPart::Edge(ZoomEdge::Start) => stretch(ZoomEdge::Start, from),
            ZoomPart::Edge(ZoomEdge::End) => stretch(ZoomEdge::End, to),
            _ => desk.move_zoom(id, index, by.round() + shift),
        };
        Ok(Plan {
            snapped: hit.map(|hit| hit.at),
            ..Plan::from(plan?)
        })
    }

    pub fn note(&self, board: &Board, plan: &Plan) -> Option<Note> {
        let made = plan.made(board).map(|timeline| Board::new(&timeline));
        let clip = made.as_ref().unwrap_or(board).clip(&self.id)?;
        let zooms = board.desk().zooms(&clip.item);
        let zoom = zooms.get(self.index)?;
        let change = match self.part {
            ZoomPart::Edge(ZoomEdge::End) => clip.start + zoom.end() - self.span.1,
            _ => clip.start + zoom.from - self.span.0,
        };
        let length = number::seconds((zoom.end() - zoom.from) / board.fps);
        Some(Note::change(number::frames_change(change), Some(length)))
    }
}

impl Overlay<'_> {
    pub fn zooms(
        &self,
        board: &Board,
        picked: Option<&(Id, usize)>,
        hover: Option<&Target>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let end = self.scale.frame(f32::from(self.area.size.width));
        for (at, lane) in board.lanes.iter().enumerate() {
            for (index, clip) in lane.clips.iter().enumerate() {
                if clip.end() < self.scale.frame(0.0) || clip.start > end {
                    continue;
                }
                let place = clip_box(self.rows.get(at), &self.scale, clip.start, clip.duration);
                for (number, bar) in bars(board, clip, &place, &self.scale).iter().enumerate() {
                    let is_picked = picked.is_some_and(|(id, it)| id == clip.id() && *it == number);
                    let over = hover.and_then(|target| match target {
                        Target::Zoom {
                            lane,
                            clip,
                            zoom,
                            part,
                        } if (*lane, *clip, *zoom) == (at, index, number) => Some(*part),
                        _ => None,
                    });
                    self.zoom(bar, is_picked, over, window, cx);
                }
            }
        }
    }

    fn zoom(
        &self,
        bar: &Bar,
        is_picked: bool,
        over: Option<ZoomPart>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let bounds = self.placed(bar.place);
        if bounds.intersect(&self.area).is_empty() {
            return;
        }
        let (ground, ink) = match (is_picked, over.is_some()) {
            (true, _) => (theme::ACCENT, theme::WHITE),
            (_, true) => (theme::faded(0xffffff, 0.96), theme::ON_PRIMARY),
            _ => (theme::faded(0xe4e8ee, 0.86), theme::ON_PRIMARY),
        };
        let left = |x: f32| bounds.left() + px(x - bar.place.x);
        window.paint_quad(fill(bounds, ground).corner_radii(theme::RADIUS_CLIP));
        let mask = ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            let (top, bottom) = (bounds.top(), bounds.bottom());
            let moves = [
                (bounds.left(), left(bar.held)),
                (bounds.right(), left(bar.until)),
            ];
            for (end, stays) in moves.into_iter().filter(|(end, stays)| end != stays) {
                let mut shade = PathBuilder::fill();
                let corners = [point(end, bottom), point(end, top), point(stays, top)];
                shade.add_polygon(&corners, true);
                if let Ok(shade) = shade.build() {
                    window.paint_path(shade, theme::faded(0x000000, 0.45));
                }
            }
        });
        let is_tall = bar.place.h >= HEIGHT;
        let shows_cross = bar.has_cross() && (is_picked || over.is_some());
        if shows_cross {
            paint_cross(bounds, ink, window);
        }
        let room = bar.until - bar.held - if shows_cross { CROSS } else { 0.0 };
        if is_tall && room >= NAME_FROM {
            let name: SharedString = number::times(bar.zoom.growth).into();
            let at = point(left(bar.held) + px(5.0), bounds.top() + px(1.0));
            label(&name, at, 11.0, theme::MEDIUM, ink, window, cx);
        }
    }
}

fn paint_cross(bounds: Bounds<Pixels>, ink: gpui::Rgba, window: &mut Window) {
    let middle = point(bounds.right() - px(GRAB + CROSS / 2.0), bounds.center().y);
    let arm = px(3.0);
    let mut lines = PathBuilder::stroke(px(1.5));
    lines.move_to(middle - point(arm, arm));
    lines.line_to(middle + point(arm, arm));
    lines.move_to(middle + point(arm, -arm));
    lines.line_to(middle + point(-arm, arm));
    if let Ok(lines) = lines.build() {
        window.paint_path(lines, ink);
    }
}
