//! The part of a clip's picture that a zoom goes to, drawn on it as a box with the canvas's shape.

use gpui::{
    App, Context, IntoElement, MouseDownEvent, ParentElement as _, Styled as _, Window, div, px,
};
use uncut_core::clip_box::Rect;
use uncut_core::plan::Zoom;
use uncut_model::Id;

use super::super::area::plate;
use super::OnPicture;
use super::handles::{Sight, paint_areas, paint_box};
use super::shape::{Point, Shape};
use crate::desk::Models;
use crate::number::times;
use crate::parts::{hold, release_hold, words};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{clip_to_zoom, zoom_to};

/// A click without a pull goes this close.
const CLICKED: f64 = 2.0;
/// A shorter pull, in points, is a click.
const LEAST: f64 = 6.0;

pub struct HeldZoom {
    item: Id,
    from: Point,
    pub to: Option<Drawn>,
}

pub struct Drawn {
    part: Rect,
    pub note: String,
}

/// Starts or stops drawing the part that the selected clip zooms to.
pub fn draw_zoom(models: &Models, window: &mut Window, cx: &mut App) {
    if models.desk.read(cx).zooming.is_some() {
        models.desk.update(cx, |desk, cx| desk.stop_drawing(cx));
        return;
    }
    let frame = models.transport.read(cx).frame().floor();
    let session = models.session.read(cx);
    let Some(board) = session.kept_board() else {
        return;
    };
    let id = match clip_to_zoom(&board, &session.selected, frame) {
        Ok(id) => id,
        Err(why) => {
            models
                .session
                .update(cx, |session, cx| session.edit(Err(why), window, cx));
            return;
        }
    };
    let clip = board.clip(&id).filter(|clip| !clip.holds(frame));
    let start = clip.map(|clip| clip.start);
    models.transport.update(cx, |transport, cx| {
        transport.pause();
        if let Some(start) = start {
            transport.seek(start, cx);
        }
    });
    models.session.update(cx, |session, cx| {
        if !session.selected.contains(&id) {
            session.set_selection(vec![id.clone()], cx);
        }
    });
    models
        .desk
        .update(cx, |desk, cx| desk.zoom_in_picture(Some(id), cx));
}

/// The box with the canvas's shape from the point of the press towards the pointer.
fn pulled(from: Point, to: Point, (width, height): (f64, f64)) -> Rect {
    let (across, down) = (to.0 - from.0, to.1 - from.1);
    let w = across.abs().max(down.abs() * width / height);
    let h = w * height / width;
    Rect {
        x: if across < 0.0 { from.0 - w } else { from.0 },
        y: if down < 0.0 { from.1 - h } else { from.1 },
        w,
        h,
    }
}

fn around((x, y): Point, (width, height): (f64, f64)) -> Rect {
    let (w, h) = (width / CLICKED, height / CLICKED);
    Rect {
        x: x - w / 2.0,
        y: y - h / 2.0,
        w,
        h,
    }
}

impl OnPicture {
    /// The clip that gets a zoom, while its part can be drawn.
    pub(super) fn zooming(&self, cx: &App) -> Option<Id> {
        let id = self.models.desk.read(cx).zooming.clone()?;
        let board = self.models.session.read(cx).kept_board()?;
        let frame = self.models.transport.read(cx).frame();
        board.clip(&id)?.holds(frame).then_some(id)
    }

    /// The part that shows for what was drawn.
    fn drawn(&self, id: &Id, asked: &Rect, cx: &App) -> Option<Drawn> {
        let board = self.models.session.read(cx).kept_board()?;
        let frame = self.models.transport.read(cx).frame().floor();
        let part = board.desk().part_to_zoom(id, frame, asked).ok()?;
        let growth = board.project.canvas.width / part.w;
        Some(Drawn {
            part,
            note: times(growth),
        })
    }

    pub(super) fn take_zoom(
        &mut self,
        event: &MouseDownEvent,
        sight: &Sight,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = self.zooming(cx) else {
            return false;
        };
        self.zoom = Some(HeldZoom {
            item,
            from: sight.on_canvas(event.position),
            to: None,
        });
        let this = cx.weak_entity();
        let give_up = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.give_up(window, cx)).ok();
        };
        hold(give_up, cx);
        cx.notify();
        true
    }

    /// False when no box is drawn.
    pub(super) fn pull_zoom(&mut self, at: Point, cx: &mut Context<Self>) -> bool {
        let Some(held) = &self.zoom else {
            return false;
        };
        let Some((sight, canvas)) = self.sight(cx).zip(self.canvas_size(cx)) else {
            return true;
        };
        let far = (at.0 - held.from.0).abs().max((at.1 - held.from.1).abs());
        let is_pulled = held.to.is_some() || far * sight.scale >= LEAST;
        let to = is_pulled.then(|| pulled(held.from, at, canvas));
        let to = to.and_then(|asked| self.drawn(&held.item, &asked, cx));
        if let Some(held) = &mut self.zoom {
            held.to = to;
        }
        cx.notify();
        true
    }

    /// False when none was drawn.
    pub(super) fn drop_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(held) = self.zoom.take() else {
            return false;
        };
        release_hold(cx);
        cx.notify();
        let part = match held.to {
            Some(to) => Some(to.part),
            None => self.canvas_size(cx).map(|size| around(held.from, size)),
        };
        let Some(part) = part else { return true };
        let frame = self.models.transport.read(cx).frame().floor();
        let Some(board) = self.models.session.read(cx).kept_board() else {
            return true;
        };
        let plan = zoom_to(&board, &held.item, &part, frame);
        let made = plan.as_ref().ok().and_then(|plan| plan.made(&board));
        if let Some(made) = made {
            self.stop_drawing(cx);
            self.show_zoomed(&held.item, &Board::new(&made), frame, cx);
        }
        self.models
            .session
            .update(cx, |session, cx| session.edit(plan, window, cx));
        true
    }

    /// Goes to where the new zoom has arrived, with the zoom picked in the timeline.
    fn show_zoomed(&self, id: &Id, made: &Board, frame: f64, cx: &mut Context<Self>) {
        let Some(clip) = made.clip(id) else { return };
        let local = frame - clip.start;
        let zooms = made.desk().zooms(&clip.item);
        let is_new = |zoom: &Zoom| zoom.from <= local && local <= zoom.held;
        let Some(index) = zooms.iter().rposition(is_new) else {
            return;
        };
        self.models.transport.update(cx, |transport, cx| {
            transport.seek(clip.start + zooms[index].held, cx);
        });
        let picked = Some((id.clone(), index));
        self.models
            .stage
            .update(cx, |stage, cx| stage.pick_zoom(picked, cx));
    }

    fn canvas_size(&self, cx: &App) -> Option<(f64, f64)> {
        let board = self.models.session.read(cx).kept_board()?;
        Some((board.project.canvas.width, board.project.canvas.height))
    }

    /// The box that is drawn, else the part that the zoom at the playhead shows.
    pub(super) fn paint_zoom(&self, id: &Id, sight: &Sight, window: &mut Window, cx: &App) {
        let drawn = self.zoom.as_ref().and_then(|held| held.to.as_ref());
        let board = self.models.session.read(cx).kept_board();
        let frame = self.models.transport.read(cx).frame().floor();
        let now = || board.as_ref()?.desk().zoomed_part(id, frame);
        let Some(part) = drawn.map(|drawn| drawn.part).or_else(now) else {
            return;
        };
        let Some((w, h)) = self.canvas_size(cx) else {
            return;
        };
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        };
        let canvas = Shape {
            area: whole,
            turn: 0.0,
        };
        let dark = theme::faded(0x000000, if drawn.is_some() { 0.55 } else { 0.3 });
        paint_areas(sight, &canvas, &[whole, part], dark, window);
        let shape = Shape {
            area: part,
            turn: 0.0,
        };
        paint_box(sight, &shape, theme::WHITE, 1.5, window);
    }

    pub(super) fn zoom_hint(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        self.zooming(cx).filter(|_| self.zoom.is_none())?;
        let hint = "Draw a box around the part to zoom to. Esc leaves.";
        let hint = plate().child(words(hint, theme::SMALL, theme::TEXT));
        let row = div().absolute().top(px(12.0)).left_0().right_0();
        Some(row.flex().justify_center().child(hint))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pulled_box_has_the_shape_of_the_canvas_on_every_side_of_the_press() {
        let canvas = (1600.0, 900.0);
        let of = |to| {
            let Rect { x, y, w, h } = pulled((800.0, 450.0), to, canvas);
            [x, y, w, h]
        };
        assert_eq!(of((960.0, 460.0)), [800.0, 450.0, 160.0, 90.0]);
        assert_eq!(of((790.0, 360.0)), [640.0, 360.0, 160.0, 90.0]);
    }
}
