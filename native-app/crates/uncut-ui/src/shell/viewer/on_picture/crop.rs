//! The crop of the selected clip, changed in the picture: its edges and corners are pulled, and the
//! picture slides under it.

use gpui::{App, Context, CursorStyle, MouseDownEvent, Pixels, Point as Place, Window};
use uncut_core::clip_box::Rect;
use uncut_model::{Id, ItemType};

use super::handles::{NEAR, Offers, Sight, cursor_of, paint_areas, paint_box};
use super::pull::{Aim, Pull};
use super::shape::{Grip, Manner, Point, Shape, turned};
use super::snap::{Guide, Lines};
use super::{OnPicture, is_pulled};
use crate::parts::{hold, release_hold};
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{Placement, crop_now, crops_the_inside, set_crop};
use crate::values::{Keep, Value, apply_while_cropping, picture_box, read};

#[derive(Clone, Debug)]
pub struct Cropped {
    item: Id,
    /// The box of the clip.
    whole: Shape,
    /// The part of the box with a picture, and what is kept of it, from the corner of the box.
    room: Rect,
    kept: Rect,
    /// How much larger the box is than its own numbers say.
    grown: f64,
    /// The clip's own place.
    place: Point,
    hides_inside: bool,
}

pub struct HeldCrop {
    cropped: Cropped,
    pull: Pull,
    from: Point,
    pressed: Place<Pixels>,
    lines: Lines,
    pub to: Option<Recropped>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recropped {
    kept: Rect,
    place: Placement,
    pub guides: Vec<Guide>,
    pub note: String,
}

pub fn can_crop(clip: &Clip) -> bool {
    matches!(clip.item.item_type, ItemType::Clip | ItemType::Component)
}

/// The longest way from one box to another, both held at the same point, that stays in the room.
fn within_room(from: &Rect, to: &Rect, room: &Rect) -> Rect {
    let share = |from: f64, to: f64, end: f64| match (to - end).abs() > f64::EPSILON {
        true if (to > end) == (to > from) && (to - from).abs() > f64::EPSILON => {
            ((end - from) / (to - from)).clamp(0.0, 1.0)
        }
        _ => 1.0,
    };
    let part = [
        (from.x, to.x, room.x, to.x < room.x),
        (from.y, to.y, room.y, to.y < room.y),
        (
            from.x + from.w,
            to.x + to.w,
            room.x + room.w,
            to.x + to.w > room.x + room.w,
        ),
        (
            from.y + from.h,
            to.y + to.h,
            room.y + room.h,
            to.y + to.h > room.y + room.h,
        ),
    ];
    let part = part.into_iter().filter(|(.., is_past)| *is_past);
    let part = part.map(|(from, to, end, _)| share(from, to, end));
    let part = part.fold(1.0, f64::min);
    let on = |from: f64, to: f64| from + (to - from) * part;
    Rect {
        x: on(from.x, to.x),
        y: on(from.y, to.y),
        w: on(from.w, to.w),
        h: on(from.h, to.h),
    }
}

fn cut_to(area: &Rect, room: &Rect) -> Rect {
    let (x, y) = (area.x.max(room.x), area.y.max(room.y));
    Rect {
        x,
        y,
        w: (area.x + area.w).min(room.x + room.w) - x,
        h: (area.y + area.h).min(room.y + room.h) - y,
    }
}

impl Cropped {
    fn new(board: &Board, clip: &Clip, whole: Shape, frame: f64) -> Self {
        let (room, kept) = crop_now(board, clip, frame);
        let grown = picture_box(board, clip, frame).grown;
        let at = |value| read(board, clip, value, frame);
        Self {
            item: clip.item.id.clone(),
            whole,
            room: room.scaled_about((0.0, 0.0), grown),
            kept: kept.scaled_about((0.0, 0.0), grown),
            grown,
            place: (at(Value::X), at(Value::Y)),
            hides_inside: crops_the_inside(&clip.item),
        }
    }

    /// What is kept, on the canvas.
    pub fn shape(&self) -> Shape {
        let Rect { x, y, w, h } = self.kept;
        let middle = self.whole.outside((x + w / 2.0, y + h / 2.0));
        Shape {
            area: Rect {
                x: middle.0 - w / 2.0,
                y: middle.1 - h / 2.0,
                w,
                h,
            },
            turn: self.whole.turn,
        }
    }

    fn in_box(&self, shape: &Shape) -> Rect {
        let middle = self.whole.within(shape.middle());
        let (w, h) = (shape.area.w, shape.area.h);
        Rect {
            x: middle.0 - w / 2.0,
            y: middle.1 - h / 2.0,
            w,
            h,
        }
    }

    fn pulled(&self, grip: Grip, by: Point, aim: &Aim, lines: &Lines) -> Recropped {
        let now = self.shape();
        let manner = Manner {
            is_free: !aim.shift,
            from_middle: aim.from_middle,
        };
        let mut pulled = now.pulled(grip, by, manner);
        let mut guides = Vec::new();
        if aim.shift && !grip.is_corner() {
            let grown = match grip.0 {
                0 => pulled.area.h / now.area.h,
                _ => pulled.area.w / now.area.w,
            };
            pulled = now.sized(now.scaled(grown), Shape::fixed(grip, manner));
        } else if aim.snaps {
            (pulled, guides) = lines.size(&now, pulled, grip, manner);
        }
        let to = self.in_box(&pulled);
        let kept = match aim.shift {
            true => within_room(&self.kept, &to, &self.room),
            false => cut_to(&to, &self.room),
        };
        let side = |length: f64| (length / self.grown).round();
        let note = format!("{} × {}", side(kept.w), side(kept.h));
        Recropped {
            kept,
            place: Placement::default(),
            guides,
            note,
        }
    }

    /// The crop stays where it is on the canvas, and the picture moves until it ends there.
    fn slid(&self, by: Point, is_level: bool) -> Recropped {
        let mut by = turned(by, -self.whole.turn);
        if is_level {
            match by.0.abs() > by.1.abs() {
                true => by.1 = 0.0,
                false => by.0 = 0.0,
            }
        }
        let (kept, room) = (&self.kept, &self.room);
        let stays = |at: f64, by: f64, start: f64, free: f64| {
            (at - by).min(start + free.max(0.0)).max(start).round()
        };
        let x = stays(kept.x, by.0, room.x, room.w - kept.w);
        let y = stays(kept.y, by.1, room.y, room.h - kept.h);
        let way = turned((kept.x - x, kept.y - y), self.whole.turn);
        Recropped {
            kept: Rect { x, y, ..*kept },
            place: Placement {
                x: Some(self.place.0 + way.0),
                y: Some(self.place.1 + way.1),
                ..Placement::default()
            },
            guides: Vec::new(),
            note: format!("{}, {}", (x / self.grown).round(), (y / self.grown).round()),
        }
    }
}

impl HeldCrop {
    pub fn cursor(&self, turn: f64) -> CursorStyle {
        match self.pull {
            Pull::Move => CursorStyle::ClosedHand,
            pull => cursor_of(pull, turn),
        }
    }
}

impl OnPicture {
    /// The clip whose crop is changed, as far as that can be seen now.
    pub(super) fn cropped(&mut self, cx: &App) -> Option<Cropped> {
        let id = self.models.desk.read(cx).cropped.clone()?;
        let board = self.models.session.read(cx).kept_board()?;
        let place = board.find(&id)?;
        let clip = board.at(place);
        if board.lock_of(place).is_some() || !can_crop(clip) {
            return None;
        }
        let frame = self.models.transport.read(cx).frame();
        let whole = self.shape_of(&id, cx)?;
        let mut cropped = Cropped::new(&board, clip, whole, frame);
        if let Some(to) = self.crop.as_ref().and_then(|held| held.to.as_ref()) {
            cropped.kept = to.kept;
        }
        Some(cropped)
    }

    /// The handle or the edge of the crop at a point.
    pub(super) fn crop_pull(
        &self,
        cropped: &Cropped,
        at: Place<Pixels>,
        sight: &Sight,
    ) -> Option<Pull> {
        let shape = cropped.shape();
        let handles = sight.handles(&shape, Offers::Crop, self.viewer.get());
        let edge = || shape.edge_at(sight.on_canvas(at), NEAR / sight.scale);
        super::near(&handles, at).or_else(|| edge().map(Pull::Size))
    }

    pub(super) fn crop_in_picture(&self, id: Option<Id>, cx: &mut Context<Self>) {
        let desk = self.models.desk.clone();
        desk.update(cx, |desk, cx| desk.crop_in_picture(id, cx));
    }

    pub(super) fn stop_drawing(&self, cx: &mut Context<Self>) {
        let desk = self.models.desk.clone();
        desk.update(cx, |desk, cx| desk.stop_drawing(cx));
    }

    /// The crop and the zoom that are drawn are left with another selection.
    pub(super) fn keep_drawing(&self, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let desk = self.models.desk.read(cx);
        let drawn_on = desk.cropped.as_ref().or(desk.zooming.as_ref());
        if drawn_on.is_some_and(|id| !session.selected.contains(id)) {
            self.stop_drawing(cx);
        }
    }

    /// Takes the crop or the picture under it. A press beside the clip leaves the crop.
    pub(super) fn take_crop(
        &mut self,
        event: &MouseDownEvent,
        sight: &Sight,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(cropped) = self.cropped(cx) else {
            return false;
        };
        let at = sight.on_canvas(event.position);
        let pull = self.crop_pull(&cropped, event.position, sight);
        let is_done = event.click_count == 2 || !cropped.whole.holds(at);
        if pull.is_none() && is_done {
            self.crop_in_picture(None, cx);
            return event.click_count == 2;
        }
        self.crop = Some(HeldCrop {
            cropped,
            pull: pull.unwrap_or(Pull::Move),
            from: at,
            pressed: event.position,
            lines: self.lines(sight, cx),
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

    /// False when no crop is held.
    pub(super) fn pull_crop(
        &mut self,
        at: Place<Pixels>,
        aim: &Aim,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(held) = &mut self.crop else {
            return false;
        };
        if held.to.is_none() && !is_pulled(at - held.pressed) {
            return true;
        }
        let by = (aim.at.0 - held.from.0, aim.at.1 - held.from.1);
        held.to = Some(match held.pull {
            Pull::Size(grip) => held.cropped.pulled(grip, by, aim, &held.lines),
            _ => held.cropped.slid(by, aim.shift),
        });
        self.keep_crop_as(Keep::Draft, window, cx);
        cx.notify();
        true
    }

    fn keep_crop_as(&self, keep: Keep, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = &self.crop else { return };
        let Some(to) = &held.to else { return };
        let id = &held.cropped.item;
        let kept = to.kept.scaled_about((0.0, 0.0), 1.0 / held.cropped.grown);
        let planned = |board: &Board, frame| set_crop(board, id, &kept, &to.place, frame);
        apply_while_cropping(&self.models, keep, planned, window, cx);
    }

    /// False when none was held.
    pub(super) fn drop_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.crop.is_none() {
            return false;
        }
        release_hold(cx);
        self.keep_crop_as(Keep::Edit, window, cx);
        self.crop = None;
        cx.notify();
        true
    }

    pub(super) fn paint_crop(&self, cropped: &Cropped, sight: &Sight, window: &mut Window) {
        let hidden = match cropped.hides_inside {
            true => vec![cropped.kept],
            false => vec![cropped.room, cropped.kept],
        };
        let dark = theme::faded(0x000000, 0.6);
        paint_areas(sight, &cropped.whole, &hidden, dark, window);
        let shape = cropped.shape();
        paint_box(sight, &shape, theme::WHITE, 1.5, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    fn cropped(turn: f64) -> Cropped {
        Cropped {
            item: "shot".into(),
            whole: Shape {
                area: area(100.0, 50.0, 800.0, 400.0),
                turn,
            },
            room: area(0.0, 0.0, 800.0, 400.0),
            kept: area(200.0, 100.0, 400.0, 200.0),
            grown: 1.0,
            place: (100.0, 50.0),
            hides_inside: false,
        }
    }

    fn aim(shift: bool) -> Aim {
        Aim {
            at: (0.0, 0.0),
            shift,
            from_middle: false,
            snaps: false,
        }
    }

    #[test]
    fn a_pulled_crop_ends_at_the_picture_and_keeps_its_shape_with_shift() {
        let lines = Lines::default();
        let pulled = |grip, by, shift| {
            let kept = cropped(0.0).pulled(grip, by, &aim(shift), &lines).kept;
            [kept.x, kept.y, kept.w, kept.h].map(f64::round)
        };
        let corner = Grip(1, 1);
        let free = pulled(corner, (900.0, 40.0), false);
        assert_eq!(free, [200.0, 100.0, 600.0, 240.0]);
        let shaped = pulled(corner, (900.0, 450.0), true);
        assert_eq!(shaped, [200.0, 100.0, 600.0, 300.0]);
        let edge = pulled(Grip(1, 0), (100.0, 0.0), true);
        assert_eq!(edge, [200.0, 75.0, 500.0, 250.0]);
    }

    #[test]
    fn a_picture_slides_under_the_crop_until_it_ends() {
        for turn in [0.0, 90.0] {
            let before = cropped(turn);
            let to = before.slid(turned((30.0, -500.0), turn), false);
            assert_eq!((to.kept.x, to.kept.y), (170.0, 200.0));
            let (x, y) = turned((30.0, -100.0), turn);
            let place = (to.place.x.unwrap() - 100.0, to.place.y.unwrap() - 50.0);
            assert!((place.0 - x).abs() < 1e-6 && (place.1 - y).abs() < 1e-6);
            let after = Cropped {
                whole: before.whole.moved(place),
                kept: to.kept,
                ..before.clone()
            };
            let (one, other) = (before.shape().middle(), after.shape().middle());
            assert!((one.0 - other.0).abs() < 1e-6 && (one.1 - other.1).abs() < 1e-6);
        }
    }
}
