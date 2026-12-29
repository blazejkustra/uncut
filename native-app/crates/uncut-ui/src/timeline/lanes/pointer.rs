//! What a press, a drag and a release do on the lanes.

use gpui::{
    App, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
    px,
};
use uncut_model::Id;

use super::Lanes;
use super::holds::is_key_press;
use crate::parts::go_home;
use crate::session::Pick;
use crate::stage::{PickedKey, Tool};
use crate::stills::Stills;
use crate::timeline::board::Board;
use crate::timeline::drag::{Drag, Kind};
use crate::timeline::geometry::Target;
use crate::timeline::plan::move_into_sync;

/// Within this distance of an edge a drag scrolls the lanes.
const SCROLL_ZONE: f32 = 28.0;
const SCROLL_STEP: f32 = 14.0;

impl Lanes {
    pub(super) fn press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        go_home(window, cx);
        self.pressed_at = Some(event.position);
        self.skim(None, cx);
        let Some(board) = self.board(cx) else { return };
        let tool = self.models.stage.update(cx, |stage, _| {
            stage.use_tool();
            stage.tool
        });
        let from = self.content(event.position, cx);
        if tool == Tool::Hand || event.button == MouseButton::Middle {
            self.drag = Some(Drag::new(Kind::Pan, from, event.position, None));
            return;
        }
        let modifiers = event.modifiers;
        let solo = modifiers.alt || !self.models.stage.read(cx).linking;
        let target = self.target(event.position, &board, cx);
        if !matches!(target, Target::Curve { .. } | Target::Mark { .. }) {
            self.models
                .stage
                .update(cx, |stage, cx| stage.pick_key(None, cx));
        }
        let adds_key = is_key_press(&target, &modifiers);
        match target {
            Target::Drift { lane, clip } if tool == Tool::Select => {
                let id = board.lanes[lane].clips[clip].item.id.clone();
                self.models.session.update(cx, |session, cx| {
                    session.edit(move_into_sync(&board, &id), window, cx);
                });
            }
            Target::Transition {
                lane,
                clip,
                is_edge,
            } if tool == Tool::Select => {
                self.press_transition(&board, (lane, clip), is_edge, event, cx);
            }
            Target::Sound { lane, clip, part } if tool == Tool::Select && !modifiers.modified() => {
                self.press_sound(&board, (lane, clip), part, event, cx);
            }
            Target::Clip { .. }
            | Target::Trim { .. }
            | Target::Sound { .. }
            | Target::Drift { .. }
            | Target::Transition { .. }
                if tool == Tool::Blade =>
            {
                let hand = self.hand(event.position, &modifiers, cx);
                self.press_blade(&board, hand, window, cx);
            }
            Target::Clip { lane, clip }
            | Target::Trim { lane, clip, .. }
            | Target::Sound { lane, clip, .. }
            | Target::Drift { lane, clip }
            | Target::Transition { lane, clip, .. }
                if matches!(tool, Tool::Slip | Tool::Roll) =>
            {
                self.press_slide(&board, (lane, clip), tool, event, cx);
            }
            Target::Clip { lane, clip }
            | Target::Sound { lane, clip, .. }
            | Target::Drift { lane, clip }
            | Target::Transition { lane, clip, .. } => {
                let id = board.lanes[lane].clips[clip].item.id.clone();
                if event.click_count == 2 && self.open_clip(&board, &id, cx) {
                    return;
                }
                if event.click_count == 2 {
                    self.go_to_card(&board, &id, event.position, cx);
                }
                self.press_clip(&board, id, event, (solo, adds_key), cx);
            }
            Target::Trim { lane, clip, edge } => {
                let clip = &board.lanes[lane].clips[clip];
                let id = clip.item.id.clone();
                self.models.session.update(cx, |session, cx| {
                    session.select(&id, Pick::Only, solo, cx);
                });
                let snap = self.trim_snap(&board, &id, edge, cx);
                self.drag = Some(Drag::new(
                    Kind::Trim { id, edge },
                    from,
                    event.position,
                    snap,
                ));
            }
            Target::Curve { lane, row, key } => {
                self.press_curve(&board, (lane, row), key, event, window, cx);
            }
            Target::Mark { lane, clip, frame } => {
                self.press_mark(&board, (lane, clip), frame, cx);
            }
            Target::Zoom {
                lane,
                clip,
                zoom,
                part,
            } => {
                self.press_zoom(&board, (lane, clip), (zoom, part), event, window, cx);
            }
            Target::Empty { .. } => {
                let adds = modifiers.shift || modifiers.platform;
                let before = match adds {
                    true => self.models.session.read(cx).selected.clone(),
                    false => Vec::new(),
                };
                let kind = Kind::Marquee { before };
                self.drag = Some(Drag::new(kind, from, event.position, None));
            }
        }
        cx.notify();
    }

    /// Slip takes the clip, Roll the cut nearer to the pointer.
    fn press_slide(
        &mut self,
        board: &Board,
        (lane, clip): (usize, usize),
        tool: Tool,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let clip = &board.lanes[lane].clips[clip];
        let id = clip.item.id.clone();
        self.models.session.update(cx, |session, cx| {
            session.select(&id, Pick::Only, false, cx);
        });
        let at = self.scale(cx).frame(self.local(event.position, cx).0);
        let is_left = at < clip.start + clip.duration / 2.0;
        let words = String::new();
        let kind = match tool {
            Tool::Slip => Kind::Slip { id, words },
            _ => Kind::Roll {
                id: board.desk().roll_target(&id, is_left),
                words,
            },
        };
        let from = self.content(event.position, cx);
        self.drag = Some(Drag::new(kind, from, event.position, None));
    }

    fn press_clip(
        &mut self,
        board: &Board,
        id: Id,
        event: &MouseDownEvent,
        (solo, adds_key): (bool, bool),
        cx: &mut Context<Self>,
    ) {
        let session = self.models.session.clone();
        let was_selected = session.read(cx).selected.contains(&id);
        let how = match (event.modifiers.shift, event.modifiers.platform) {
            (true, _) => Pick::Range,
            (_, true) => Pick::Toggle,
            _ => Pick::Only,
        };
        let waits = was_selected && how != Pick::Range;
        if !waits {
            session.update(cx, |session, cx| session.select(&id, how, solo, cx));
        }
        let mut ids = vec![id.clone()];
        ids.extend(
            session
                .read(cx)
                .selected
                .iter()
                .filter(|it| **it != id)
                .cloned(),
        );
        let from = self.content(event.position, cx);
        let copies = event.modifiers.alt;
        let moving: &[Id] = if copies { &[] } else { &ids };
        let snap = self.snap(board, moving, cx);
        let kind = match copies {
            true => Kind::copy(board, &ids),
            false => Kind::Move { ids },
        };
        let mut drag = Drag::new(kind, from, event.position, snap);
        drag.picks = waits.then_some((id, how));
        drag.adds_key = adds_key;
        self.drag = Some(drag);
    }

    pub(super) fn drag_to(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.content(event.position, cx);
        let Some(board) = self.board(cx) else { return };
        let (rows, scale) = (self.rows(&board, cx), self.scale(cx));
        let linking = self.models.stage.read(cx).linking;
        let is_alone = self.models.session.read(cx).is_alone();
        let Some(drag) = &mut self.drag else { return };
        (drag.last, drag.pointer) = (drag.pointer, event.position);
        if drag.is_pan() {
            let by = drag.last - drag.pointer;
            let lanes = rows.total();
            self.models.stage.update(cx, |stage, cx| {
                stage.scroll_by(f64::from(f32::from(by.x)), by.y.into(), lanes, cx);
            });
            return;
        }
        drag.now = now;
        drag.is_real |= drag.has_moved();
        if !drag.is_real {
            return;
        }
        if let Kind::Marquee { .. } = drag.kind {
            let ids = drag.caught(&board, &rows, &scale, linking);
            self.models
                .session
                .update(cx, |session, cx| session.set_selection(ids, cx));
        } else {
            let mates = linking && !is_alone;
            let planned = drag.plan_for(&board, &rows, &scale, &event.modifiers, mates);
            drag.plan = planned.map(|plan| plan?.with_locked_mates(&board));
            let plan = drag.good_plan();
            self.models
                .session
                .update(cx, |session, cx| session.preview(plan, cx));
            if let Some(pair) = drag.pair(&board) {
                self.models
                    .stills
                    .update(cx, |stills, cx| stills.show(pair, cx));
            }
        }
        self.scroll_at_edge(event.clone(), window, cx);
        cx.notify();
    }

    /// Keeps scrolling while a drag is held at an edge.
    fn scroll_at_edge(
        &mut self,
        event: MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = self.bounds.get();
        let pull = |at: Pixels, from: Pixels, to: Pixels| match () {
            () if at < from + px(SCROLL_ZONE) => -SCROLL_STEP,
            () if at > to - px(SCROLL_ZONE) => SCROLL_STEP,
            () => 0.0,
        };
        let across = pull(event.position.x, area.left(), area.right());
        let down = pull(event.position.y, area.top(), area.bottom());
        if self.is_scrolling || (across, down) == (0.0, 0.0) {
            return;
        }
        let Some(board) = self.board(cx) else { return };
        let lanes = self.rows(&board, cx).total();
        let place = |this: &Self, cx: &App| {
            let stage = this.models.stage.read(cx);
            (stage.scale().scroll, stage.scroll_y)
        };
        let before = place(self, cx);
        self.models.stage.update(cx, |stage, cx| {
            stage.scroll_by(f64::from(across), down / 2.0, lanes, cx);
        });
        if place(self, cx) == before {
            return;
        }
        self.is_scrolling = true;
        cx.on_next_frame(window, move |this, window, cx| {
            this.is_scrolling = false;
            if this.drag.is_some() {
                this.drag_to(&event, window, cx);
            }
        });
    }

    pub(super) fn release(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag.take() else { return };
        self.hide_stills(&drag, cx);
        cx.notify();
        let session = self.models.session.clone();
        if drag.is_real {
            if let Kind::Key { id, curve, to, .. } = &drag.kind {
                let picked = PickedKey {
                    item: id.clone(),
                    curve: *curve,
                    frame: to.0,
                };
                self.models
                    .stage
                    .update(cx, |stage, cx| stage.pick_key(Some(picked), cx));
            }
            if let Some(plan) = drag.plan {
                session.update(cx, |session, cx| session.edit(plan, window, cx));
            }
            return;
        }
        if drag.adds_key {
            self.add_volume_key(window, cx);
            return;
        }
        if let Some((id, how)) = &drag.picks {
            let solo = event.modifiers.alt || !self.models.stage.read(cx).linking;
            session.update(cx, |session, cx| session.select(id, *how, solo, cx));
        }
        match &drag.kind {
            Kind::Marquee { .. } => self.click_space(event, cx),
            Kind::Sound(hold) => self.click_sound(hold, cx),
            Kind::Zoom(held) => self.show_zoom(&held.id, held.index, cx),
            Kind::Trim { id, edge } => {
                if let Some(board) = self.board(cx) {
                    self.click_edge(&board, id, *edge, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn hide_stills(&self, drag: &Drag, cx: &mut Context<Self>) {
        if matches!(drag.kind, Kind::Slip { .. } | Kind::Roll { .. }) {
            self.models.stills.update(cx, Stills::clear);
        }
    }

    /// Moves the playhead and selects the gap under the pointer.
    pub(super) fn click_space(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(board) = self.board(cx) else { return };
        let (x, y) = self.local(event.position, cx);
        let frame = self.scale(cx).frame(x);
        let lane = self.rows(&board, cx).at(y);
        let gap = lane.and_then(|lane| board.gap_at(lane, frame));
        self.models
            .session
            .update(cx, |session, cx| session.set_gap(gap, cx));
        self.models
            .transport
            .update(cx, |transport, cx| transport.seek(frame, cx));
    }

    /// Gives up a drag. True if there was one.
    pub fn cancel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.elements.update(cx, |elements, cx| elements.cancel(cx)) {
            return true;
        }
        let drag = self.drag.take();
        if let Some(drag) = &drag {
            self.hide_stills(drag, cx);
        }
        let was_dragging = drag.is_some() | self.incoming.take().is_some();
        if was_dragging {
            self.models
                .session
                .update(cx, |session, cx| session.preview(None, cx));
            cx.notify();
        }
        was_dragging
    }

    pub(super) fn hover(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let board = self.board(cx);
        let target = at.zip(board).map(|(at, board)| self.target(at, &board, cx));
        let is_something = |target: &Target| {
            !matches!(
                target,
                Target::Empty { .. } | Target::Curve { key: None, .. }
            )
        };
        let target = target.filter(is_something);
        if target != self.hover {
            self.hover = target;
            cx.notify();
        }
    }
}
