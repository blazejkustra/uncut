//! The lanes with the clips, and everything the pointer does on them.

mod arrived;
mod blade;
mod holds;
mod keys;
mod menus;
mod skim;
mod taken;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::accesskit;
use gpui::{
    App, AppContext as _, Bounds, Context, CursorStyle, DispatchPhase, DragMoveEvent, Element as _,
    Entity, ExternalPaths, FocusHandle, Hitbox, HitboxBehavior, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, PinchEvent, Pixels, Point, Render, Role, ScrollEvent,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use uncut_model::Id;
use uncut_protocol::{Import, MediaImport, call};

use super::board::{Board, Clip};
use super::drag::{Drag, Kind};
use super::element_rows::ElementRows;
use super::geometry::{Edge, Rows, Scale, Target};
use super::heard::{Heard, beats_at};
use super::incoming::{EffectDrag, Incoming, MediaDrag, NewDrag, SoundDrag, What};
use super::key_lanes::KeyLanes;
use super::overlay::Overlay;
use super::paint::{Scene, signs_of};
use super::plan::{Snap, move_into_sync, pull};
use super::sound_line::Part;
use crate::away;
use crate::desk::{Models, Section};
use crate::host::Rect;
use crate::imports::is_table;
use crate::menus::open_library;
use crate::parts::{Popups, Toast, go_home};
use crate::preferences::preferences;
use crate::session::Pick;
use crate::shell::link_of;
use crate::stage::{PickedKey, Tool};
use crate::stills::Stills;
use crate::theme;
use blade::Cut;
use holds::is_key_press;

/// Within this distance of an edge a drag scrolls the lanes.
const SCROLL_ZONE: f32 = 28.0;
const SCROLL_STEP: f32 = 14.0;
/// The playhead's cap lies in the ruler, this far above the lanes.
pub const CAP_ABOVE: f32 = 17.0;

pub struct Lanes {
    pub(super) models: Models,
    pub(super) heard: Heard,
    elements: Entity<ElementRows>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
    /// Where the button last went down.
    /// The preview shows the frame under the pointer because of the lanes.
    skims: bool,
    pressed_at: Option<Point<Pixels>>,
    incoming: Option<Incoming>,
    hover: Option<Target>,
    blade: Option<Cut>,
    /// As the lanes saw it last.
    known: Option<Arc<Board>>,
    is_scrolling: bool,
    /// The playhead's frame while it is on a key.
    lit: Option<f64>,
    pub focus: FocusHandle,
    pub draws: u64,
    pub painted: Rc<Cell<usize>>,
}

impl Lanes {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |this, _, cx| {
            this.hear(cx);
            this.welcome(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&models.analyses, |this, _, cx| this.hear(cx))
            .detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.popups, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.transport, |this, transport, cx| {
            let lit = this.lit_at(transport.read(cx).frame().floor(), cx);
            if lit != this.lit {
                this.lit = lit;
                cx.notify();
            }
        })
        .detach();
        Self {
            elements: cx.new(|cx| ElementRows::new(models.clone(), cx)),
            models,
            heard: Heard::default(),
            bounds: Rc::default(),
            drag: None,
            skims: false,
            pressed_at: None,
            incoming: None,
            hover: None,
            blade: None,
            known: None,
            is_scrolling: false,
            lit: None,
            focus: cx.focus_handle().tab_stop(true),
            draws: 0,
            painted: Rc::default(),
        }
    }

    /// Where the lanes are in the window.
    #[cfg(feature = "driver")]
    pub fn place(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    #[cfg(feature = "driver")]
    pub fn incoming(&self) -> Option<&Incoming> {
        self.incoming.as_ref()
    }

    fn board(&self, cx: &App) -> Option<Arc<Board>> {
        self.models.session.read(cx).kept_board()
    }

    fn rows(&self, board: &Board, cx: &App) -> Rows {
        self.models.stage.read(cx).rows(board)
    }

    pub(super) fn scale(&self, cx: &App) -> Scale {
        self.models.stage.read(cx).scale()
    }

    /// A point of the window in the lanes: across from their left edge, down over all of them.
    pub(super) fn local(&self, at: Point<Pixels>, cx: &App) -> (f32, f32) {
        let inside = at - self.bounds.get().origin;
        let down = self.models.stage.read(cx).scroll_y;
        (inside.x.into(), f32::from(inside.y) + down)
    }

    fn content(&self, at: Point<Pixels>, cx: &App) -> (f64, f32) {
        let (x, y) = self.local(at, cx);
        (f64::from(x) + self.scale(cx).scroll, y)
    }

    fn snap(&self, board: &Board, moving: &[Id], cx: &App) -> Option<Snap> {
        let moving = moving.iter().flat_map(|id| board.with_mates(id)).collect();
        let beats = beats_at(&self.heard.beats, self.scale(cx).per_frame);
        self.snap_to(cx, |playhead| {
            board.desk().snap_targets(playhead, &moving, Some(&beats))
        })
    }

    fn trim_snap(&self, board: &Board, id: &str, edge: Edge, cx: &App) -> Option<Snap> {
        let beats = beats_at(&self.heard.beats, self.scale(cx).per_frame);
        let mut snap = self.snap_to(cx, |playhead| {
            let desk = board.desk();
            desk.trim_snap_targets(playhead, id, edge.into(), Some(&beats))
        })?;
        let mates = board.mates(id).into_iter().filter_map(|id| board.clip(id));
        let edges: Vec<f64> = mates.flat_map(|mate| [mate.start, mate.end()]).collect();
        snap.targets.retain(|target| !edges.contains(target));
        Some(snap)
    }

    /// None while snapping is off.
    fn snap_to(&self, cx: &App, targets: impl FnOnce(f64) -> Vec<f64>) -> Option<Snap> {
        let is_on = self.models.stage.read(cx).snapping;
        is_on.then(|| Snap {
            targets: targets(self.models.transport.read(cx).frame()),
            threshold: pull(self.scale(cx).per_frame),
        })
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    fn drag_to(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    fn release(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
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
            Kind::Trim { id, edge } => {
                if let Some(board) = self.board(cx) {
                    self.click_edge(&board, id, *edge, cx);
                }
            }
            _ => {}
        }
    }

    fn hide_stills(&self, drag: &Drag, cx: &mut Context<Self>) {
        if matches!(drag.kind, Kind::Slip { .. } | Kind::Roll { .. }) {
            self.models.stills.update(cx, Stills::clear);
        }
    }

    /// Moves the playhead and selects the gap under the pointer.
    fn click_space(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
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

    /// Walks from item to item while the timeline itself has the keyboard.
    fn walk(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (across, down) = match event.keystroke.key.as_str() {
            "left" => (-1, 0),
            "right" => (1, 0),
            "up" => (0, -1),
            "down" => (0, 1),
            _ => return,
        };
        let Some(board) = self
            .board(cx)
            .filter(|_| !event.keystroke.modifiers.modified())
        else {
            return;
        };
        cx.stop_propagation();
        window.prevent_default();
        let selected = self.models.session.read(cx).selected.first().cloned();
        let playhead = self.models.transport.read(cx).frame();
        let next = board.neighbour(selected.as_deref(), across, down, playhead);
        if let Some(id) = next {
            self.models
                .session
                .update(cx, |session, cx| session.select(&id, Pick::Only, false, cx));
        }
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

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(16.0));
        let (across, down) = (f32::from(delta.x), f32::from(delta.y));
        let Some(board) = self.board(cx) else { return };
        let lanes = self.rows(&board, cx).total();
        let x = self.local(event.position, cx).0;
        let lane = self.rows(&board, cx).at(self.local(event.position, cx).1);
        let lane = lane.filter(|_| event.modifiers.alt && !event.modifiers.platform);
        if let Some(lane) = lane {
            let lane = &board.lanes[lane];
            self.models.stage.update(cx, |stage, cx| {
                stage.grow_lane(lane.id(), lane.kind, down / 4.0, cx);
            });
            return;
        }
        self.models.stage.update(cx, |stage, cx| {
            if event.modifiers.platform {
                let factor = (f64::from(down).clamp(-200.0, 200.0) * 0.006).exp();
                stage.zoom_to(stage.scale().per_frame * factor, x, cx);
            } else if event.modifiers.shift && across == 0.0 {
                stage.scroll_by(f64::from(-down), 0.0, lanes, cx);
            } else {
                stage.scroll_by(f64::from(-across), -down, lanes, cx);
            }
        });
    }

    fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let x = self.local(event.position, cx).0;
        self.models.stage.update(cx, |stage, cx| {
            let factor = f64::from(1.0 + event.delta).clamp(0.5, 2.0);
            stage.zoom_to(stage.scale().per_frame * factor, x, cx);
        });
    }

    fn hover(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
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

    fn cursor(&self, cx: &App) -> CursorStyle {
        if let Some(drag) = &self.drag {
            return match drag.kind {
                Kind::Trim { .. }
                | Kind::Slip { .. }
                | Kind::Roll { .. }
                | Kind::Stretch { .. } => CursorStyle::ResizeLeftRight,
                Kind::Sound(ref hold) => cursor_of(hold.part),
                Kind::Marquee { .. } => CursorStyle::Arrow,
                Kind::Move { .. } | Kind::Copy { .. } if !drag.is_real => CursorStyle::PointingHand,
                Kind::Copy { .. } => CursorStyle::DragCopy,
                Kind::Key { .. } => CursorStyle::PointingHand,
                _ => CursorStyle::ClosedHand,
            };
        }
        match (self.models.stage.read(cx).tool, &self.hover) {
            (Tool::Hand, _) => CursorStyle::OpenHand,
            (Tool::Blade, _) => CursorStyle::Crosshair,
            (Tool::Slip | Tool::Roll, Some(Target::Clip { .. })) => CursorStyle::ResizeLeftRight,
            (_, Some(Target::Trim { .. } | Target::Transition { is_edge: true, .. })) => {
                CursorStyle::ResizeLeftRight
            }
            (Tool::Select, Some(Target::Sound { part, .. })) => cursor_of(*part),
            (_, Some(_)) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        }
    }

    fn place_playhead(&self, cx: &mut Context<Self>) {
        let area = self.bounds.get();
        let scale = self.scale(cx);
        let (left, top) = (f64::from(area.left()), f64::from(area.top()));
        let clip = Rect {
            x: left,
            y: top - f64::from(CAP_ABOVE),
            w: area.size.width.into(),
            h: f64::from(area.size.height) + f64::from(CAP_ABOVE),
        };
        let shows = !self.models.popups.read(cx).is_open() && area.size.height > px(0.0);
        let place = shows.then_some((left - scale.scroll, scale.per_frame, clip));
        self.models
            .transport
            .update(cx, |transport, _| transport.place_playhead(place));
    }

    fn paint(&mut self, area: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let (Some(board), Some(kept)) = (session.board(), session.kept_board()) else {
            return;
        };
        let selected = session.selected.iter().cloned().collect();
        let (gap, cut) = (session.gap.clone(), session.cut.clone());
        let rows = self.rows(&board, cx);
        let stage = self.models.stage.read(cx);
        let (scale, scroll_y) = (stage.scale(), stage.scroll_y);
        let marks = (stage.mark_in, stage.mark_out);
        let over = Overlay {
            area,
            rows: &rows,
            scale,
            scroll_y,
        };
        over.marks(marks, board.end, window);
        over.stretches(&board, window);
        let scene = Scene {
            board: &board,
            rows: &rows,
            scale,
            scroll_y,
            selected: &selected,
            pictures: &self.models.pictures.clone(),
            beats: &self.heard.beats,
            curves: &self.heard.curves,
            blocks: &self.heard.blocks,
            lifted: self.drag.as_ref().map_or(&[], Drag::dragged),
        };
        self.painted.set(scene.paint(area, window, cx));
        over.locked(&board, window);
        if let Some(gap) = gap {
            over.gap(&board, &gap, window, cx);
        }
        if let Some(marked) = &self.models.desk.read(cx).marked {
            over.marked(&board, marked, window);
        }
        let keys = KeyLanes {
            kept: &kept,
            board: &board,
            rows: &rows,
            scale,
            scroll_y,
            picked: self.models.stage.read(cx).picked.as_ref(),
            lit: self.lit,
        };
        keys.paint(area, window);
        let hover = self.hover.as_ref().filter(|_| self.drag.is_none());
        over.cuts(&board, cut.as_ref(), hover, window, cx);
        over.sound_handles(&board, hover, window);
        over.edge(&board, self.drag.as_ref(), self.hover.as_ref(), window);
        let blade = self.blade.as_ref().filter(|cut| {
            let is_out = self.models.stage.read(cx).tool == Tool::Blade;
            is_out && cut.lane < board.lanes.len()
        });
        if let Some(cut) = blade {
            over.blade(cut, window);
        }
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.is_real) {
            over.drag(&kept, drag, window, cx);
        }
        if let Some(incoming) = &self.incoming {
            if let Some(plan) = incoming.good_plan() {
                over.landing(plan, window, cx);
            }
            if let Some(note) = incoming.note(board.fps) {
                over.note(&note, incoming.good_plan(), incoming.pointer, window, cx);
            }
        }
    }

    fn listen(&self, area: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let hitbox = area.clone();
        window.set_cursor_style(self.cursor(cx), &hitbox);
        let this = cx.entity();
        let (view, over) = (this.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !over.is_hovered(window) {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            view.update(cx, |this, cx| match event.button {
                MouseButton::Right => this.open_menu(event, window, cx),
                _ => this.press(event, window, cx),
            });
        });
        let (view, over) = (this.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let is_free = over.is_hovered(window) && !cx.has_active_drag();
            let inside = is_free.then_some(event.position);
            view.update(cx, |this, cx| match this.drag.is_some() {
                true => this.drag_to(event, window, cx),
                false => {
                    this.hover(inside, cx);
                    let hand = inside.map(|at| this.hand(at, &event.modifiers, cx));
                    this.hover_blade(hand, cx);
                    this.skim(inside, cx);
                }
            });
        });
        let view = this.clone();
        window.on_mouse_event(move |_: &MouseExitEvent, _, _, cx| {
            view.update(cx, |this, cx| this.skim(None, cx));
        });
        let view = this.clone();
        let over = hitbox.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let is_here = over.is_hovered(window);
                view.update(cx, |this, cx| {
                    this.release(event, window, cx);
                    if !is_here {
                        this.leave(cx);
                    }
                });
            }
        });
        let (view, over) = (this.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && over.should_handle_scroll(window) {
                view.update(cx, |this, cx| this.wheel(event, cx));
            }
        });
        window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                this.update(cx, |this, cx| this.pinch(event, cx));
            }
        });
    }

    /// The lanes as rows of cells, for VoiceOver.
    fn readable(&self, cx: &App) -> Vec<impl IntoElement + use<>> {
        let session = self.models.session.read(cx);
        let Some(board) = session.board() else {
            return Vec::new();
        };
        let selected = Rc::new(session.selected.clone());
        let stage = self.models.stage.read(cx);
        let (rows, scale, down) = (stage.rows(&board), stage.scale(), stage.scroll_y);
        let width = stage.width.max(1.0);
        let (from, to) = scale.around(width);
        let count = board.lanes.len();
        let rows = (0..count).map(|index| {
            let (top, height) = rows.get(index);
            let lane = &board.lanes[index];
            let name = lane.track.name.clone();
            let (board, selected) = (board.clone(), selected.clone());
            div()
                .id(("lane", index))
                .role(Role::Row)
                .aria_label(format!("{}, {name}", lane.number))
                .aria_row_index(index + 1)
                .a11y_synthetic_children(move |builder| {
                    let area = builder.parent_node().bounds().unwrap_or_default();
                    let points = area.width() / f64::from(width);
                    for clip in board.lanes[index].between(from, to) {
                        let mut node = accesskit::Node::new(Role::Cell);
                        node.set_label(spoken(&board, clip));
                        node.set_selected(selected.contains(&clip.item.id));
                        let x = |frame| area.x0 + f64::from(scale.x(frame)) * points;
                        node.set_bounds(accesskit::Rect {
                            x0: x(clip.start),
                            y0: area.y0,
                            x1: x(clip.end()),
                            y1: area.y1,
                        });
                        let id = builder.synthetic_node_id(clip.id());
                        builder.push_child(id, node);
                    }
                })
                .absolute()
                .left_0()
                .top(px(top - down))
                .w_full()
                .h(px(height))
        });
        rows.collect()
    }
}

fn cursor_of(part: Part) -> CursorStyle {
    match part {
        Part::Line => CursorStyle::ResizeUpDown,
        Part::Key(_) => CursorStyle::PointingHand,
        Part::Fade(_) => CursorStyle::ResizeLeftRight,
    }
}

/// "The lighthouse, clip, 10.6 to 14.0 seconds, linked".
fn spoken(board: &Board, clip: &Clip) -> String {
    let at = |frame: f64| format!("{:.1}", frame / board.fps);
    let linked = match board.mates(clip.id()).is_empty() {
        true => "",
        false => ", linked",
    };
    let (kind, from, to) = (clip.kind.name(), at(clip.start), at(clip.end()));
    let signs = signs_of(board, clip).into_iter();
    let signs: String = signs.map(|(_, name)| format!(", {name}")).collect();
    format!(
        "{}, {kind}, {from} to {to} seconds{linked}{signs}",
        clip.name
    )
}

pub fn names_of(paths: &ExternalPaths) -> Vec<String> {
    let paths = paths.paths().iter();
    paths.map(|path| path.display().to_string()).collect()
}

/// Files that were dropped or copied on this Mac, which may not be where the project is.
pub fn import_from_this_mac(
    models: &Models,
    mut import: Import,
    window: &mut Window,
    cx: &mut App,
) {
    if crate::shell::take_notes(&mut import.paths, models, window, cx) {
        return;
    }
    let is_shown = |path: &String| !is_table(path);
    if import.drop.is_none() && import.paths.iter().any(is_shown) {
        open_library(Section::Media, models, window, cx);
    }
    let models = models.clone();
    let files = import.paths.iter().map(PathBuf::from).collect();
    away::bring(files, window, cx, move |files, window, cx| {
        let paths = files.iter().map(|path| path.display().to_string());
        let import = Import {
            paths: paths.collect(),
            ..import
        };
        import_files(&models, import, window, cx);
    });
}

pub fn import_files(models: &Models, mut import: Import, window: &mut Window, cx: &mut App) {
    let is_here = away::of(window, cx).is_none();
    if is_here && crate::shell::take_notes(&mut import.paths, models, window, cx) {
        return;
    }
    let paths = import.paths.clone();
    let answer = call::<MediaImport>(&models.session.read(cx).client, import);
    let open = models.session.read(cx).open();
    let project = open.map_or(String::new(), |open| open.snapshot.dir.clone());
    models.imports.update(cx, |_, cx| {
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(started) => {
                    this.expect_tables(&started.job_id, &paths, window, cx);
                    this.announce(started.job_id, paths.len(), window, cx);
                }
                Err(refusal) => {
                    Popups::toast(Toast::error(refusal.message).of(project), window, cx);
                }
            })
            .ok();
        })
        .detach();
    });
}

impl Render for Lanes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws += 1;
        let (measured, painted) = (cx.entity(), cx.entity());
        let body = canvas(
            move |bounds, window, cx| {
                measured.update(cx, |this, cx| {
                    this.bounds.set(bounds);
                    this.place_playhead(cx);
                });
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, cx| {
                painted.update(cx, |this, cx| {
                    this.paint(bounds, window, cx);
                    this.listen(&hitbox, window, cx);
                });
            },
        );
        div()
            .id("lanes")
            .role(Role::Grid)
            .aria_label("Timeline")
            .track_focus(&self.focus)
            .focus_visible(|style| style.border_1().border_color(theme::ACCENT))
            .on_key_down(cx.listener(Self::walk))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme::LANE)
            .on_drag_move(
                cx.listener(|this, moved: &DragMoveEvent<MediaDrag>, _, cx| {
                    let MediaDrag { media, part, .. } = moved.drag(cx).clone();
                    this.bring(What::Media(media, part), &moved.event, cx);
                }),
            )
            .on_drag_move(
                cx.listener(|this, moved: &DragMoveEvent<ExternalPaths>, _, cx| {
                    let paths = moved.drag(cx);
                    let what = match link_of(paths) {
                        Some(_) => What::Link,
                        None => What::files(paths.paths()),
                    };
                    this.bring(what, &moved.event, cx);
                }),
            )
            .on_drop(cx.listener(|this, _: &MediaDrag, window, cx| this.take_planned(window, cx)))
            .on_drag_move(cx.listener(|this, moved: &DragMoveEvent<NewDrag>, _, cx| {
                let drag = moved.drag(cx).clone();
                this.bring(What::New(drag), &moved.event, cx);
            }))
            .on_drop(cx.listener(|this, _: &NewDrag, window, cx| this.take_planned(window, cx)))
            .on_drag_move(
                cx.listener(|this, moved: &DragMoveEvent<EffectDrag>, _, cx| {
                    let applied = moved.drag(cx).applied.clone();
                    let seconds = preferences(cx).transition_seconds;
                    this.bring(What::Effect(applied, seconds), &moved.event, cx);
                }),
            )
            .on_drop(cx.listener(|this, _: &EffectDrag, window, cx| this.take_planned(window, cx)))
            .on_drag_move(
                cx.listener(|this, moved: &DragMoveEvent<SoundDrag>, _, cx| {
                    let drag = moved.drag(cx).clone();
                    this.bring(What::Sound(drag), &moved.event, cx);
                }),
            )
            .on_drop(cx.listener(|this, drag: &SoundDrag, window, cx| {
                this.take_sound(drag, window, cx);
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.take_files(paths, window, cx);
            }))
            .child(body.absolute().size_full().into_any())
            .children(self.readable(cx))
            .children(self.readable_keys(cx))
            .child(self.elements.clone())
    }
}
