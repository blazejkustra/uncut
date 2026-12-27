//! What the lanes show over the clips: the gap, the edge under the pointer, where a drag lands and
//! the words beside the pointer.

use gpui::{App, BorderStyle, Bounds, Pixels, Point, Window, fill, outline, point, px, size};
use uncut_model::SectionState;

use super::board::{Board, Gap};
use super::drag::{Drag, Kind, Note};
use super::geometry::{Box, Edge, Rows, Scale, Target, clip_box};
use super::paint::{hatch, label, paint_line, shaped};
use super::plan::{Ghost, Plan};
use super::stretches::ink;
use crate::number;
use crate::theme;

const NEW_LANE: f32 = 28.0;

#[derive(Clone, Copy)]
pub struct Overlay<'a> {
    pub area: Bounds<Pixels>,
    pub rows: &'a Rows,
    pub scale: Scale,
    pub scroll_y: f32,
}

impl Overlay<'_> {
    pub fn placed(&self, place: Box) -> Bounds<Pixels> {
        Bounds::new(
            self.area.origin + point(px(place.x), px(place.y - self.scroll_y)),
            size(px(place.w), px(place.h)),
        )
    }

    /// The wash behind the clips from In to Out.
    pub fn marks(&self, marks: (Option<f64>, Option<f64>), end: f64, window: &mut Window) {
        if marks == (None, None) {
            return;
        }
        let (from, to) = (marks.0.unwrap_or(0.0), marks.1.unwrap_or(end));
        let (left, right) = (self.scale.x(from).max(0.0), self.scale.x(to));
        let wash = Bounds::new(
            self.area.origin + point(px(left), px(0.0)),
            size(px((right - left).max(0.0)), self.area.size.height),
        );
        window.paint_quad(fill(
            wash.intersect(&self.area),
            theme::faded(0x4a9eff, 0.05),
        ));
    }

    /// The faint wash behind the clips of each marked stretch.
    pub fn stretches(&self, board: &Board, window: &mut Window) {
        for section in board.project.sections.iter().flatten() {
            let (left, right) = (self.scale.x(section.start), self.scale.x(section.end));
            let wash = Bounds::new(
                self.area.origin + point(px(left), px(0.0)),
                size(px(right - left), self.area.size.height),
            );
            let mut ink = ink(section.state);
            ink.a = 0.05;
            window.paint_quad(fill(wash.intersect(&self.area), ink));
        }
    }

    /// The hatch of a locked clip, on the part of every clip that a locked stretch covers.
    pub fn locked(&self, board: &Board, window: &mut Window) {
        let sections = board.project.sections.iter().flatten();
        for section in sections.filter(|section| section.state == SectionState::Locked) {
            let (left, right) = (self.scale.x(section.start), self.scale.x(section.end));
            let stretch = Bounds::new(
                self.area.origin + point(px(left), px(0.0)),
                size(px(right - left), self.area.size.height),
            );
            let shown = stretch.intersect(&self.area);
            for (at, lane) in board.lanes.iter().enumerate() {
                for clip in &lane.clips {
                    let place = clip_box(self.rows.get(at), &self.scale, clip.start, clip.duration);
                    let part = self.placed(place).intersect(&shown);
                    if part.size.width > px(0.0) && part.size.height > px(0.0) {
                        window.paint_quad(fill(part, hatch()).corner_radii(px(4.0)));
                    }
                }
            }
        }
    }

    pub fn gap(&self, board: &Board, gap: &Gap, window: &mut Window, cx: &mut App) {
        let lane = board.lanes.iter().position(|lane| lane.id() == gap.track);
        let row = self.rows.get(lane.unwrap_or(0));
        let length = gap.to - gap.from;
        let bounds = self.placed(clip_box(row, &self.scale, gap.from, length));
        window
            .paint_quad(outline(bounds, theme::ACCENT, BorderStyle::Dashed).corner_radii(px(4.0)));
        if bounds.size.width > px(44.0) {
            let at = bounds.center() - point(px(14.0), px(7.0));
            let words = number::seconds(length / board.fps).into();
            label(&words, at, 11.0, theme::MEDIUM, theme::TEXT_2, window, cx);
        }
    }

    /// The item an edit of the agent is about.
    pub fn marked(&self, board: &Board, id: &str, window: &mut Window) {
        let Some(at) = board.find(id) else { return };
        let clip = board.at(at);
        let row = self.rows.get(at.lane);
        let bounds = self.placed(clip_box(row, &self.scale, clip.start, clip.duration));
        let ring = outline(bounds, theme::AGENT, BorderStyle::Solid);
        window.paint_quad(ring.border_widths(px(1.5)).corner_radii(px(4.0)));
    }

    /// The bar on the edge under the pointer, or the one being trimmed.
    pub fn edge(
        &self,
        board: &Board,
        drag: Option<&Drag>,
        hover: Option<&Target>,
        window: &mut Window,
    ) {
        let held = drag.and_then(|drag| match &drag.kind {
            Kind::Trim { id, edge } => {
                let at = board.find(id)?;
                Some((at.lane, at.clip, *edge, drag.is_stopped(board, &self.scale)))
            }
            _ => None,
        });
        let hovered = match hover {
            Some(Target::Trim { lane, clip, edge }) if drag.is_none() => {
                Some((*lane, *clip, *edge, false))
            }
            _ => None,
        };
        let Some((lane, clip, edge, is_stopped)) = held.or(hovered) else {
            return;
        };
        let Some(clip) = board.lanes.get(lane).and_then(|lane| lane.clips.get(clip)) else {
            return;
        };
        let place = clip_box(self.rows.get(lane), &self.scale, clip.start, clip.duration);
        let bounds = self.placed(place);
        let left = match edge {
            Edge::Start => bounds.left(),
            Edge::End => bounds.right() - px(6.0),
        };
        let bar = Bounds::new(point(left, bounds.top()), size(px(6.0), bounds.size.height));
        let colour = match is_stopped {
            true => theme::WARNING,
            false => theme::ACCENT,
        };
        window.paint_quad(fill(bar, colour).corner_radii(px(3.0)));
    }

    pub fn drag(&self, kept: &Board, drag: &Drag, window: &mut Window, cx: &mut App) {
        if let Kind::Marquee { .. } = drag.kind {
            let bounds = self.placed(drag.area(&self.scale));
            window.paint_quad(fill(bounds, theme::faded(0x4a9eff, 0.1)).corner_radii(px(2.0)));
            window.paint_quad(outline(bounds, theme::ACCENT, BorderStyle::Solid));
        }
        if let Some(plan) = drag.good_plan() {
            self.landing(plan, window, cx);
        }
        if let Some(note) = drag.note(kept) {
            self.note(&note, drag.pointer, window, cx);
        }
    }

    /// The items a plan adds, and the line an edge sticks to.
    pub fn landing(&self, plan: &Plan, window: &mut Window, cx: &mut App) {
        for ghost in &plan.ghosts {
            self.ghost(ghost, window, cx);
        }
        if let Some(frame) = plan.snapped {
            let x = self.area.left() + px(self.scale.x(frame));
            let line = Bounds::new(
                point(x, self.area.top()),
                size(px(1.0), self.area.size.height),
            );
            window.paint_quad(fill(line, theme::ACCENT));
        }
    }

    fn row_of(&self, ghost: &Ghost) -> (f32, f32) {
        if !ghost.is_new {
            return self.rows.get(ghost.lane);
        }
        let border = self.rows.get(ghost.lane).0;
        let is_inside = ghost.lane > 0 && ghost.lane < self.rows.len();
        let top = if is_inside {
            border - NEW_LANE / 2.0
        } else {
            border
        };
        (top, NEW_LANE)
    }

    fn ghost(&self, ghost: &Ghost, window: &mut Window, cx: &mut App) {
        let row = self.row_of(ghost);
        let bounds = self.placed(clip_box(row, &self.scale, ghost.start, ghost.duration));
        if ghost.is_new {
            let across = Bounds::new(
                point(self.area.left(), bounds.top() - px(3.0)),
                size(self.area.size.width, bounds.size.height + px(6.0)),
            );
            window.paint_quad(fill(across, theme::RAISED));
            window.paint_quad(outline(across, theme::BORDER_STRONG, BorderStyle::Dashed));
        }
        window.paint_quad(fill(bounds, theme::GHOST).corner_radii(px(4.0)));
        window.paint_quad(
            outline(bounds, theme::ACCENT, BorderStyle::Solid)
                .border_widths(px(1.5))
                .corner_radii(px(4.0)),
        );
        let inside = bounds.intersect(&self.area);
        if inside.size.width > px(48.0) {
            let at = inside.origin + point(px(7.0), px(3.0));
            let mask = gpui::ContentMask { bounds: inside };
            window.with_content_mask(Some(mask), |window| {
                let words = ghost.name.clone().into();
                label(&words, at, 11.0, theme::MEDIUM, theme::TEXT, window, cx);
            });
        }
    }

    pub fn note(&self, note: &Note, pointer: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let colour = match note.is_problem {
            true => theme::WARNING,
            false => theme::TEXT,
        };
        let words = shaped(&note.words, 11.0, theme::MEDIUM, colour, window);
        let length = note
            .length
            .as_ref()
            .map(|length| shaped(length, 11.0, theme::REGULAR, theme::TEXT_2, window));
        let length_at = words.width() + px(19.0);
        let width = match &length {
            Some(length) => length_at + length.width() + px(9.0),
            None => words.width() + px(18.0),
        };
        let left = (pointer.x + px(14.0)).min(self.area.right() - width - px(8.0));
        let top = (pointer.y + px(16.0)).min(self.area.bottom() - px(28.0));
        let plate = Bounds::new(point(left, top), size(width, px(24.0)));
        window.paint_layer(|window| {
            window.paint_quad(fill(plate, theme::POPOVER).corner_radii(px(6.0)));
            window.paint_quad(
                outline(plate, theme::BORDER_STRONG, BorderStyle::Solid).corner_radii(px(6.0)),
            );
            paint_line(&words, plate.origin + point(px(9.0), px(5.0)), window, cx);
            if let Some(length) = &length {
                paint_line(length, plate.origin + point(length_at, px(5.0)), window, cx);
            }
        });
    }
}
