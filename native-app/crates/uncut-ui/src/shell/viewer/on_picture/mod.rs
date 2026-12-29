//! Items taken hold of in the picture: selected, moved, sized and turned where they are seen.

mod crop;
mod element;
mod handles;
mod progress;
mod pull;
mod shape;
mod snap;
mod typing;
mod zooming;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, Entity, FocusHandle, Hitbox, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, PinchEvent, Pixels, Point, Render, Role,
    ScrollEvent, Size, StatefulInteractiveElement as _, Styled as _, Task, Window, canvas, div,
    point, px, size,
};
use uncut_core::Timeline;
use uncut_core::text::safe_margin;
use uncut_engine::Outline;
use uncut_model::Id;

use self::crop::{HeldCrop, can_crop};
use self::element::HeldElement;
use self::handles::{Offers, Sight, cursor_of, near, paint_box, paint_guide, paint_handles};
use self::pull::{Aim, Aimed, Held, Moving, Pull};
use self::shape::Shape;
use self::snap::{Guide, Lines};
use self::typing::Typing;
use self::zooming::HeldZoom;
pub use self::zooming::draw_zoom;
use super::framing::{Framing, PictureArea, Room};

use crate::commands::run;
use crate::desk::Models;
use crate::keymap::Command;
use crate::outlines::{outline_of, outlines_at};
use crate::parts::{go_home, hold, release_hold, words};
use crate::session::Pick;
use crate::stage::Tool;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{Placement, has_place, put};
use crate::transport::redraw_when_still;
use crate::values::{Keep, apply};

/// Points the pointer goes before a press becomes a pull.
const PULLS_AFTER: f32 = 3.0;
/// What a note beside the pointer takes at most.
const NOTE_ROOM: Size<Pixels> = size(px(96.0), px(24.0));
/// Points around a line in which a box sticks to it.
const STICKS: f64 = 6.0;
/// Presses of the arrow keys in quick succession are one edit.
const NUDGES_END_AFTER: Duration = Duration::from_millis(400);

#[derive(Clone, Debug, PartialEq)]
enum Hover {
    Handle(Pull),
    /// By its key, of the selected graphic.
    Element(String),
    Item(Id),
}

struct Nudge {
    items: Vec<Moving>,
    by: (f64, f64),
    _ends: Task<()>,
}

/// The outlines of one moment of one state of the project.
struct Seen {
    timeline: Arc<Timeline>,
    frame: f64,
    outlines: Vec<Outline>,
}

pub struct OnPicture {
    models: Models,
    picture: PictureArea,
    framing: Entity<Framing>,
    /// Where this view is in the window.
    viewer: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    seen: Option<Seen>,
    held: Option<Held>,
    element: Option<HeldElement>,
    crop: Option<HeldCrop>,
    zoom: Option<HeldZoom>,
    hover: Option<Hover>,
    nudge: Option<Nudge>,
    typing: Option<Typing>,
    /// The pointer while it drags the picture about.
    pans: Option<Point<Pixels>>,
}

impl OnPicture {
    pub fn new(
        models: Models,
        picture: PictureArea,
        framing: Entity<Framing>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.session, |this, _, cx| {
            this.keep_drawing(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.seen, |_, _, cx| cx.notify()).detach();
        cx.observe(&framing, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.elements, |_, _, cx| cx.notify())
            .detach();
        let mut was_playing = false;
        cx.observe(&models.transport, move |this, transport, cx| {
            let is_playing = transport.read(cx).is_playing();
            if was_playing != is_playing {
                was_playing = is_playing;
                this.stop_drawing(cx);
                cx.notify();
            }
        })
        .detach();
        redraw_when_still(&models.transport, cx);
        Self {
            models,
            picture,
            framing,
            viewer: Rc::default(),
            focus: cx.focus_handle(),
            seen: None,
            held: None,
            element: None,
            crop: None,
            zoom: None,
            hover: None,
            nudge: None,
            typing: None,
            pans: None,
        }
    }

    /// Nothing can be held in a picture that shows something else than the project.
    fn is_off(&self, cx: &App) -> bool {
        let desk = self.models.desk.read(cx);
        desk.is_full()
            || desk.compared.is_some()
            || self.models.transport.read(cx).source().is_some()
            || self.models.slip.read(cx).is_open()
            || self.models.stills.read(cx).shown().is_some()
            || self.models.session.read(cx).open().is_none()
    }

    fn sight(&self, cx: &App) -> Option<Sight> {
        let board = self.models.session.read(cx).kept_board()?;
        let picture = self.picture.get().filter(|picture| picture.w > 0.0)?;
        let scale = picture.w / board.project.canvas.width;
        Some(Sight { picture, scale })
    }

    /// What shows at the playhead, the lowest first, with the drag that is going on.
    fn outlines(&mut self, cx: &App) -> &[Outline] {
        let transport = self.models.transport.read(cx);
        let frame = transport.frame().floor();
        let Some(timeline) = self.models.session.read(cx).timeline() else {
            self.seen = None;
            return &[];
        };
        let is_known = self
            .seen
            .as_ref()
            .is_some_and(|seen| seen.frame == frame && Arc::ptr_eq(&seen.timeline, &timeline));
        if !is_known {
            let outlines = outlines_at(&timeline, frame);
            self.seen = Some(Seen {
                timeline,
                frame,
                outlines,
            });
        }
        self.seen.as_ref().map_or(&[], |seen| &seen.outlines)
    }

    fn shape_of(&mut self, id: &Id, cx: &App) -> Option<Shape> {
        let mut outlines = self.outlines(cx).iter();
        outlines.find(|it| it.item == *id).map(Shape::from)
    }

    /// The topmost item at a point that can be changed. A drawing over the whole picture gives way
    /// to what lies right under it, unless that fills the picture too.
    fn item_at(&mut self, at: (f64, f64), board: &Board, cx: &App) -> Option<Id> {
        let canvas = &board.project.canvas;
        let whole = (canvas.width, canvas.height);
        let mut drawing = None;
        for outline in self.outlines(cx).iter().rev() {
            let is_free = board
                .find(&outline.item)
                .is_some_and(|place| board.lock_of(place).is_none());
            if !is_free || !Shape::from(outline).holds(at) {
                continue;
            }
            if outline.is_whole {
                drawing.get_or_insert_with(|| outline.item.clone());
                continue;
            }
            let fills = outline.area.w >= whole.0 && outline.area.h >= whole.1;
            return drawing
                .filter(|_| fills)
                .or_else(|| Some(outline.item.clone()));
        }
        drawing
    }

    fn selected(&mut self, cx: &App) -> Vec<Outline> {
        let selected = self.models.session.read(cx).selected.clone();
        let outlines = self.outlines(cx).iter();
        let chosen = outlines.filter(|outline| selected.contains(&outline.item));
        chosen.cloned().collect()
    }

    /// The selected items that can be moved.
    fn moving(&mut self, cx: &App) -> Vec<Moving> {
        let Some(board) = self.models.session.read(cx).kept_board() else {
            return Vec::new();
        };
        let frame = self.models.transport.read(cx).frame();
        let selected = self.selected(cx).into_iter();
        let moving = selected.filter_map(|outline| {
            let place = board.find(&outline.item)?;
            let is_free = !outline.is_whole && board.lock_of(place).is_none();
            is_free.then(|| Moving::new(&board, board.at(place), Shape::from(&outline), frame))
        });
        moving.collect()
    }

    /// The only item that is selected, and what can be held of it.
    fn offered(&mut self, cx: &App) -> Option<(Shape, Offers)> {
        if let Some(cropped) = self.cropped(cx) {
            return Some((cropped.shape(), Offers::Crop));
        }
        let moving = self.moving(cx);
        let [one] = &moving[..] else { return None };
        let offers = match (one.can_grow, one.is_text) {
            (false, _) => Offers::Nothing,
            (true, true) => Offers::Text,
            (true, false) => Offers::Everything,
        };
        Some((one.shape, offers))
    }

    fn handles(&mut self, cx: &App) -> Vec<(Pull, Point<Pixels>)> {
        let viewer = self.viewer.get();
        let offered = self.sight(cx).zip(self.offered(cx));
        offered.map_or(Vec::new(), |(sight, (shape, offers))| {
            sight.handles(&shape, offers, viewer)
        })
    }

    fn lines(&mut self, sight: &Sight, cx: &App) -> Lines {
        let session = self.models.session.read(cx);
        let Some(board) = session.kept_board() else {
            return Lines::default();
        };
        let selected = session.selected.clone();
        let canvas = &board.project.canvas;
        let margin = safe_margin(canvas, board.project.theme.as_ref());
        let size = (canvas.width, canvas.height);
        let lines = Lines::new(size, margin, STICKS / sight.scale);
        let others = self.outlines(cx).iter();
        let others = others.filter(|it| !it.is_whole && !selected.contains(&it.item));
        others.fold(lines, |lines, other| {
            lines.beside(Shape::from(other).bounds())
        })
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.end_nudge(Keep::Edit, window, cx);
        let is_hand = self.models.stage.read(cx).tool == Tool::Hand;
        if event.button == MouseButton::Middle || is_hand {
            self.pans = Some(event.position);
            cx.notify();
            return;
        }
        let Some((sight, board)) = self
            .sight(cx)
            .zip(self.models.session.read(cx).kept_board())
        else {
            return;
        };
        if self.point_into_typed(event, &sight, cx) {
            return;
        }
        self.models.transport.read(cx).pause();
        window.focus(&self.focus, cx);
        self.models
            .stage
            .update(cx, |stage, cx| stage.pick_key(None, cx));
        if self.take_zoom(event, &sight, cx) {
            return;
        }
        let was_cropped = self.cropped(cx).is_some();
        if self.take_crop(event, &sight, cx) {
            return;
        }
        let handles = self.handles(cx);
        let pull = near(&handles, event.position).filter(|_| !was_cropped);
        if let Some(pull) = pull {
            self.take(pull, None, event.position, &sight, cx);
            return;
        }
        if self.take_element(event, &sight, cx) {
            return;
        }
        let at = sight.on_canvas(event.position);
        let under = self.item_at(at, &board, cx);
        if event.click_count == 2
            && let Some(id) = &under
        {
            if self.type_into(id, window, cx) {
                return;
            }
            if board.clip(id).is_some_and(can_crop) {
                self.crop_in_picture(Some(id.clone()), cx);
                return;
            }
        }
        let is_more = event.modifiers.platform || event.modifiers.shift;
        let held = self
            .moving(cx)
            .iter()
            .any(|item| item.shape.holds(at) && !is_more);
        match (&under, held) {
            (_, true) => {}
            (Some(id), _) => {
                let how = if is_more { Pick::Toggle } else { Pick::Only };
                let session = self.models.session.clone();
                session.update(cx, |session, cx| {
                    session.select(id, how, event.modifiers.alt, cx);
                });
            }
            (None, _) => {
                let session = self.models.session.clone();
                session.update(cx, |session, cx| session.set_selection(Vec::new(), cx));
                go_home(window, cx);
                return;
            }
        }
        let clicked = under.filter(|_| held);
        self.take(Pull::Move, clicked, event.position, &sight, cx);
    }

    fn take(
        &mut self,
        pull: Pull,
        under: Option<Id>,
        at: Point<Pixels>,
        sight: &Sight,
        cx: &mut Context<Self>,
    ) {
        let items = self.moving(cx);
        self.held = Some(Held {
            pull,
            from: sight.on_canvas(at),
            pressed: at,
            items,
            lines: self.lines(sight, cx),
            under,
            to: None,
        });
        let this = cx.weak_entity();
        let give_up = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.give_up(window, cx)).ok();
        };
        hold(give_up, cx);
        cx.notify();
    }

    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.held = None;
        self.element = None;
        self.crop = None;
        self.zoom = None;
        self.keep(&Aimed::default(), Keep::Nothing, window, cx);
        cx.notify();
    }

    fn keep(&self, to: &Aimed, keep: Keep, window: &mut Window, cx: &mut Context<Self>) {
        let planned = |board: &Board, frame: f64| to.plan(board, frame);
        apply(&self.models, keep, planned, window, cx);
    }

    fn pointer(
        &mut self,
        at: Point<Pixels>,
        keys: &Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(from) = self.pans {
            self.pans = Some(at);
            let by = at - from;
            let by = (by.x.into(), by.y.into());
            self.reframe(|framing, room| framing.moved(room, by), window, cx);
            return;
        }
        let Some(sight) = self.sight(cx) else { return };
        if self.point_while_typing(at, &sight, cx) {
            return;
        }
        if self.element.is_some() {
            self.carry_element(at, keys, &sight, window, cx);
            return;
        }
        let snapping = self.models.stage.read(cx).snapping;
        let aim = Aim {
            at: sight.on_canvas(at),
            shift: keys.shift,
            from_middle: keys.alt,
            snaps: snapping != keys.platform,
        };
        if self.pull_zoom(aim.at, cx) || self.pull_crop(at, &aim, window, cx) {
            return;
        }
        let Some(held) = &self.held else {
            self.look_at(at, &sight, cx);
            return;
        };
        if held.items.is_empty() || (held.to.is_none() && !is_pulled(at - held.pressed)) {
            return;
        }
        let models = self.models.clone();
        let mut measure = |id: &Id, place: &Placement| {
            let frame = models.transport.read(cx).frame();
            let board = models.session.read(cx).kept_board()?;
            let plan = put(&board, id, place, frame, "").ok()?;
            let laid = outline_of(&plan.made(&board)?, frame, id)?;
            Some(Shape::from(&laid))
        };
        let to = held.aim(&aim, &mut measure);
        self.keep(&to, Keep::Draft, window, cx);
        if let Some(held) = &mut self.held {
            held.to = Some(to);
        }
        cx.notify();
    }

    fn look_at(&mut self, at: Point<Pixels>, sight: &Sight, cx: &mut Context<Self>) {
        let is_playing = self.models.transport.read(cx).is_playing();
        let is_inside = self.viewer.get().contains(&at);
        let hover = if is_playing || !is_inside || self.zooming(cx).is_some() {
            None
        } else {
            let handle = match self.cropped(cx) {
                Some(cropped) => self.crop_pull(&cropped, at, sight),
                None => near(&self.handles(cx), at),
            };
            let handle = handle.map(Hover::Handle);
            let board = self.models.session.read(cx).kept_board();
            let at = sight.on_canvas(at);
            handle
                .or_else(|| self.element_at(at, sight, cx).map(Hover::Element))
                .or_else(|| self.item_at(at, board.as_ref()?, cx).map(Hover::Item))
        };
        if hover != self.hover {
            self.hover = hover;
            cx.notify();
        }
    }

    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pans.take().is_some() {
            cx.notify();
        }
        self.let_go_of_typed();
        if self.drop_zoom(window, cx) || self.drop_crop(window, cx) || self.drop_element(window, cx)
        {
            return;
        }
        let Some(held) = self.held.take() else {
            return;
        };
        release_hold(cx);
        match (held.to, held.under) {
            (Some(to), _) => self.keep(&to, Keep::Edit, window, cx),
            (None, Some(id)) => {
                let session = self.models.session.clone();
                session.update(cx, |session, cx| {
                    let is_alone = session.selected.len() == 1 && session.selected[0] == id;
                    if !is_alone {
                        session.select(&id, Pick::Only, false, cx);
                    }
                });
            }
            (None, None) => {}
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (stroke, keys) = (&event.keystroke, &event.keystroke.modifiers);
        if self.typing.is_some() {
            return;
        }
        let is_plain = !(keys.platform || keys.control || keys.alt);
        let step = if keys.shift { 10.0 } else { 1.0 };
        let way = match stroke.key.as_str() {
            "left" => Some((-step, 0.0)),
            "right" => Some((step, 0.0)),
            "up" => Some((0.0, -step)),
            "down" => Some((0.0, step)),
            _ => None,
        };
        if let Some(way) = way.filter(|_| is_plain) {
            if self.nudge(way, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        let is_undo = stroke.key == "z" && keys.platform;
        if self.nudge.is_some() && (is_undo || stroke.key == "escape") {
            cx.stop_propagation();
            self.end_nudge(Keep::Nothing, window, cx);
            return;
        }
        self.end_nudge(Keep::Edit, window, cx);
        match stroke.key.as_str() {
            "escape" if self.leave_element(cx) => cx.stop_propagation(),
            "space" if is_plain => {
                cx.stop_propagation();
                run(Command::Play, &self.models, window, cx);
            }
            "enter" if is_plain && self.models.desk.read(cx).cropped.is_some() => {
                cx.stop_propagation();
                self.crop_in_picture(None, cx);
            }
            "enter" if is_plain => {
                let selected = self.models.session.read(cx).selected.clone();
                if let [one] = &selected[..]
                    && self.type_into(one, window, cx)
                {
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    /// False when there is nothing to move.
    fn nudge(&mut self, way: (f64, f64), window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_off(cx) || self.models.transport.read(cx).is_playing() {
            return false;
        }
        let (items, by) = match self.nudge.take() {
            Some(nudge) => (nudge.items, nudge.by),
            None => (self.moving(cx), (0.0, 0.0)),
        };
        if items.is_empty() {
            return false;
        }
        let ends = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(NUDGES_END_AFTER).await;
            this.update_in(cx, |this, window, cx| {
                this.end_nudge(Keep::Edit, window, cx);
            })
            .ok();
        });
        let nudge = Nudge {
            items,
            by: (by.0 + way.0, by.1 + way.1),
            _ends: ends,
        };
        self.keep(&nudge.aimed(), Keep::Draft, window, cx);
        self.nudge = Some(nudge);
        cx.notify();
        true
    }

    fn end_nudge(&mut self, keep: Keep, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(nudge) = self.nudge.take() {
            self.keep(&nudge.aimed(), keep, window, cx);
            cx.notify();
        }
    }

    fn room(&self, window: &Window, cx: &App) -> Option<Room> {
        let board = self.models.session.read(cx).kept_board()?;
        let size = self.viewer.get().size;
        Some(Room {
            size: (size.width.into(), size.height.into()),
            canvas: (board.project.canvas.width, board.project.canvas.height),
            inset: f64::from(super::INSET),
            density: f64::from(window.scale_factor()),
        })
    }

    fn reframe(
        &self,
        change: impl FnOnce(Framing, &Room) -> Framing,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(room) = self.room(window, cx) else {
            return;
        };
        self.framing.update(cx, |framing, cx| {
            *framing = change(*framing, &room);
            cx.notify();
        });
    }

    fn zoom(&self, by: f64, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let at = at - self.viewer.get().origin;
        let at = (at.x.into(), at.y.into());
        self.reframe(|framing, room| framing.zoomed_at(room, by, at), window, cx);
    }

    fn scroll(&self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(16.0));
        let (across, down) = (f64::from(delta.x), f64::from(delta.y));
        if event.modifiers.platform || event.modifiers.control {
            let by = (down.clamp(-200.0, 200.0) * 0.006).exp();
            self.zoom(by, event.position, window, cx);
        } else if self.framing.read(cx).zoom.is_some() {
            self.reframe(
                |framing, room| framing.moved(room, (across, down)),
                window,
                cx,
            );
        }
    }

    fn listen(&self, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let (this, over) = (cx.entity(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let is_mine = matches!(event.button, MouseButton::Left | MouseButton::Middle);
            if phase == DispatchPhase::Bubble && is_mine && over.is_hovered(window) {
                window.prevent_default();
                cx.stop_propagation();
                this.update(cx, |this, cx| this.press(event, window, cx));
            }
        });
        let this = cx.entity();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                this.update(cx, |this, cx| {
                    this.pointer(event.position, &event.modifiers, window, cx);
                });
            }
        });
        let this = cx.entity();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                this.update(cx, |this, cx| this.let_go(window, cx));
            }
        });
        let (this, over) = (cx.entity(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && over.should_handle_scroll(window) {
                cx.stop_propagation();
                this.update(cx, |this, cx| this.scroll(event, window, cx));
            }
        });
        let (this, over) = (cx.entity(), hitbox.clone());
        window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && over.is_hovered(window) {
                let by = f64::from(1.0 + event.delta).clamp(0.5, 2.0);
                this.update(cx, |this, cx| this.zoom(by, event.position, window, cx));
            }
        });
    }

    fn cursor(&mut self, cx: &App) -> CursorStyle {
        let is_hand = self.models.stage.read(cx).tool == Tool::Hand;
        if self.pans.is_some() {
            return CursorStyle::ClosedHand;
        }
        if is_hand {
            return CursorStyle::OpenHand;
        }
        if let Some(typing) = &self.typing {
            return match typing.is_under_pointer {
                true => CursorStyle::IBeam,
                false => CursorStyle::Arrow,
            };
        }
        if self.zooming(cx).is_some() {
            return CursorStyle::Crosshair;
        }
        if let Some(cursor) = self.element_cursor(cx) {
            return cursor;
        }
        let turn = self.offered(cx).map_or(0.0, |(shape, _)| shape.turn);
        if let Some(held) = &self.crop {
            return held.cursor(turn);
        }
        if let Some(held) = &self.held {
            return match held.pull {
                Pull::Move if held.items.is_empty() => CursorStyle::Arrow,
                Pull::Move => CursorStyle::ClosedHand,
                pull => cursor_of(pull, turn),
            };
        }
        let selected = &self.models.session.read(cx).selected;
        match &self.hover {
            Some(Hover::Handle(pull)) => cursor_of(*pull, turn),
            Some(Hover::Item(id)) if selected.contains(id) => match self.selected_graphic(cx) {
                Some(_) => CursorStyle::Arrow,
                None => CursorStyle::OpenHand,
            },
            Some(Hover::Item(_)) => CursorStyle::PointingHand,
            Some(Hover::Element(_)) | None => CursorStyle::Arrow,
        }
    }

    fn paint(&mut self, window: &mut Window, cx: &App) {
        let Some(sight) = self.sight(cx) else { return };
        self.paint_guides(&sight, window, cx);
        if self.typing.is_some() {
            self.paint_typing(&sight, window, cx);
            return;
        }
        if self.models.transport.read(cx).is_playing() {
            return;
        }
        if let Some(id) = self.zooming(cx) {
            self.paint_zoom(&id, &sight, window, cx);
            return;
        }
        if let Some(Hover::Item(id)) = self.hover.clone()
            && self.held.is_none()
            && !self.models.session.read(cx).selected.contains(&id)
            && let Some(shape) = self.shape_of(&id, cx)
        {
            paint_box(&sight, &shape, theme::faded(0x4a9eff, 0.7), 1.0, window);
        }
        if let Some(cropped) = self.cropped(cx) {
            self.paint_crop(&cropped, &sight, window);
            paint_handles(&self.handles(cx), window);
            return;
        }
        let has_element = self.has_element(cx);
        for outline in self.selected(cx) {
            let colour = match has_element {
                true => theme::faded(0x4a9eff, 0.4),
                false => theme::ACCENT,
            };
            paint_box(&sight, &Shape::from(&outline), colour, 1.5, window);
        }
        self.paint_elements(&sight, window, cx);
        let is_moving = matches!(&self.held, Some(held) if held.to.is_some());
        if !is_moving && self.nudge.is_none() {
            paint_handles(&self.handles(cx), window);
        }
    }

    fn paint_guides(&self, sight: &Sight, window: &mut Window, cx: &App) {
        let board = self.models.session.read(cx).kept_board();
        if let Some(board) = board.filter(|_| self.framing.read(cx).has_guides) {
            let canvas = &board.project.canvas;
            let margin = safe_margin(canvas, board.project.theme.as_ref());
            let size = (canvas.width, canvas.height);
            handles::paint_thirds(sight, size, margin, window);
        }
        for guide in self.guides() {
            paint_guide(sight, *guide, theme::WARNING, window);
        }
    }

    /// What the thing in the hand sticks to.
    fn guides(&self) -> &[Guide] {
        let item = self.held.as_ref().and_then(|held| held.to.as_ref());
        let element = self.element.as_ref().and_then(|held| held.to.as_ref());
        let crop = self.crop.as_ref().and_then(|held| held.to.as_ref());
        let guides = item.map(|to| &to.guides);
        let guides = guides.or(crop.map(|to| &to.guides));
        let guides = guides.or(element.map(|to| &to.guides));
        guides.map_or(&[], Vec::as_slice)
    }

    fn note(&self, window: &Window) -> Option<impl IntoElement> {
        let item = self.held.as_ref().and_then(|held| held.to.as_ref());
        let element = self.element.as_ref().and_then(|held| held.to.as_ref());
        let crop = self.crop.as_ref().and_then(|held| held.to.as_ref());
        let note = item.map(|to| &to.note);
        let zoom = self.zoom.as_ref().and_then(|held| held.to.as_ref());
        let note = note.or(crop.map(|to| &to.note));
        let note = note.or(zoom.map(|to| &to.note));
        let note = note.or(element.map(|to| &to.note))?;
        let viewer = self.viewer.get();
        let at = note_place(window.mouse_position() - viewer.origin, viewer.size);
        let plate = div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .px(px(6.0))
            .py(px(2.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::faded(0x000000, 0.8))
            .child(words(note.clone(), theme::SMALL, theme::TEXT));
        Some(plate)
    }

    /// What a test compares: where the handles of the selected item are in the window.
    #[cfg(feature = "driver")]
    pub fn told(&mut self, cx: &App) -> serde_json::Value {
        use serde_json::json;
        let at = |place: Point<Pixels>| json!([f32::from(place.x), f32::from(place.y)]);
        let handles = self.handles(cx).into_iter();
        let handles = handles.map(|(pull, place)| (format!("{pull:?}"), at(place)));
        let handles = serde_json::Map::from_iter(handles);
        let sight = self.sight(cx);
        let boxes = self.selected(cx).into_iter().filter_map(|outline| {
            let shape = Shape::from(&outline);
            let middle = sight.as_ref()?.in_window(shape.middle());
            let area = outline.area;
            Some(json!({
                "id": outline.item, "at": at(middle), "turn": outline.turn,
                "area": [area.x, area.y, area.w, area.h],
            }))
        });
        let boxes: Vec<_> = boxes.collect();
        json!({
            "boxes": boxes,
            "handles": handles,
            "guides": self.guides().len(),
            "elements": self.told_elements(cx),
            "typing": self.typing.is_some(),
            "typed": self.told_typing(cx),
            "crops": self.cropped(cx).is_some(),
            "zooms": self.zooming(cx).is_some(),
            "scale": sight.map(|sight| sight.scale),
            "picture": sight.map(|sight| {
                let picture = sight.picture;
                [picture.x, picture.y, picture.w, picture.h]
            }),
        })
    }
}

fn is_pulled(way: Point<Pixels>) -> bool {
    way.x.abs() > px(PULLS_AFTER) || way.y.abs() > px(PULLS_AFTER)
}

impl Nudge {
    fn aimed(&self) -> Aimed {
        Aimed {
            places: self.items.iter().map(|item| item.moved(self.by)).collect(),
            verb: "Move",
            ..Aimed::default()
        }
    }
}

/// Under the pointer when there is room, else over it, and whole at the right edge.
fn note_place(pointer: Point<Pixels>, viewer: Size<Pixels>) -> Point<Pixels> {
    let under = pointer.y + px(18.0);
    let has_room = under + NOTE_ROOM.height <= viewer.height;
    let top = match has_room {
        true => under,
        false => pointer.y - px(14.0) - NOTE_ROOM.height,
    };
    point(
        (pointer.x + px(14.0)).min(viewer.width - NOTE_ROOM.width),
        top,
    )
}

impl Render for OnPicture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.measure_elements(cx);
        let is_off = self.is_off(cx);
        let (this, viewer) = (cx.entity(), self.viewer.clone());
        let layer = canvas(
            move |bounds, window, _| {
                viewer.set(bounds);
                (!is_off).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
            },
            move |_, hitbox: Option<Hitbox>, window, cx| {
                let Some(hitbox) = hitbox else { return };
                this.update(cx, |this, cx| {
                    let cursor = this.cursor(cx);
                    window.set_cursor_style(cursor, &hitbox);
                    this.paint(window, cx);
                    this.listen(&hitbox, window, cx);
                });
            },
        );
        let name = self.name(cx);
        let field = self.typing_field(cx);
        let progress = self.progress(cx);
        div()
            .id("on-picture")
            .role(Role::Group)
            .aria_label(name)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(layer.absolute().inset_0().size_full())
            .children(progress)
            .children(self.zoom_hint(cx))
            .children(self.note(window))
            .children(field)
    }
}

impl OnPicture {
    /// What VoiceOver says of the picture: what is selected in it, and that the arrow keys move it.
    fn name(&self, cx: &App) -> String {
        let session = self.models.session.read(cx);
        let board = session.kept_board();
        let clip = board
            .as_ref()
            .and_then(|board| board.clip(session.selected.first()?));
        if let Some(clip) = clip.filter(|_| self.models.desk.read(cx).cropped.is_some()) {
            return format!("Crop of {} in the picture, Escape leaves it", clip.name);
        }
        clip.map_or("Items in the picture".to_string(), |clip| {
            match has_place(&clip.item) {
                true => format!("{} in the picture, the arrow keys move it", clip.name),
                false => format!(
                    "{} fills the picture, a click picks its elements",
                    clip.name
                ),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_beside_the_pointer_stays_whole_at_the_edges_of_the_viewer() {
        let viewer = size(px(488.0), px(500.0));
        let place = |x: f32, y: f32| note_place(point(px(x), px(y)), viewer);
        assert_eq!(place(100.0, 100.0), point(px(114.0), px(118.0)));
        assert_eq!(place(480.0, 100.0), point(px(392.0), px(118.0)));
        assert_eq!(place(480.0, 490.0), point(px(392.0), px(452.0)));
    }
}
