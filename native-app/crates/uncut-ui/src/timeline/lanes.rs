//! The lanes with the clips, and everything the pointer does on them.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::accesskit;
use gpui::{
    App, BorderStyle, Bounds, Context, CursorStyle, DispatchPhase, Element as _, ExternalPaths,
    FocusHandle, Hitbox, HitboxBehavior, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PinchEvent,
    Pixels, Point, Render, Role, ScrollEvent, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, fill, outline, point, px, size,
};
use uncut_model::Id;
use uncut_protocol::{DropPlace, Import, MediaImport, call};

use super::board::{Board, Clip};
use super::drag::{Drag, Kind, Note};
use super::geometry::{Edge, Rows, Scale, Target, clip_box, target_at};
use super::paint::{Scene, label, paint_line, shaped};
use super::plan::blade;
use super::snap::Snap;
use crate::desk::Models;
use crate::host::Rect;
use crate::parts::{Popups, go_home};
use crate::session::{Pick, Session};
use crate::stage::Tool;
use crate::theme;

/// Within this distance of an edge a drag scrolls the lanes.
const SCROLL_ZONE: f32 = 28.0;
const SCROLL_STEP: f32 = 14.0;
/// The playhead's cap lies in the ruler, this far above the lanes.
pub const CAP_ABOVE: f32 = 17.0;

pub struct Lanes {
    models: Models,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
    hover: Option<Target>,
    is_scrolling: bool,
    pub focus: FocusHandle,
    pub draws: u64,
    pub painted: Rc<Cell<usize>>,
}

impl Lanes {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.popups, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            bounds: Rc::default(),
            drag: None,
            hover: None,
            is_scrolling: false,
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

    fn board(&self, cx: &App) -> Option<Arc<Board>> {
        self.models.session.read(cx).kept_board()
    }

    fn rows(&self, board: &Board, cx: &App) -> Rows {
        self.models.stage.read(cx).rows(board)
    }

    fn scale(&self, cx: &App) -> Scale {
        self.models.stage.read(cx).scale()
    }

    /// A point of the window in the lanes: across from their left edge, down over all of them.
    fn local(&self, at: Point<Pixels>, cx: &App) -> (f32, f32) {
        let inside = at - self.bounds.get().origin;
        let down = self.models.stage.read(cx).scroll_y;
        (inside.x.into(), f32::from(inside.y) + down)
    }

    fn target(&self, at: Point<Pixels>, board: &Board, cx: &App) -> Target {
        let (x, y) = self.local(at, cx);
        target_at(board, &self.rows(board, cx), &self.scale(cx), x, y)
    }

    fn content(&self, at: Point<Pixels>, cx: &App) -> (f64, f32) {
        let (x, y) = self.local(at, cx);
        (f64::from(x) + self.scale(cx).scroll, y)
    }

    fn snap(&self, board: &Board, moving: &[Id], cx: &App) -> Snap {
        if !self.models.stage.read(cx).snapping {
            return Snap::off();
        }
        let mut without: Vec<&str> = moving.iter().map(String::as_str).collect();
        for id in moving {
            without.extend(board.mates(id));
        }
        let playhead = self.models.transport.read(cx).frame();
        Snap::new(board, playhead, &without, self.scale(cx).per_frame)
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        go_home(window, cx);
        let Some(board) = self.board(cx) else { return };
        let tool = self.models.stage.read(cx).tool;
        let from = self.content(event.position, cx);
        if tool == Tool::Hand || event.button == MouseButton::Middle {
            self.drag = Some(Drag::new(Kind::Pan, from, event.position, Snap::off()));
            return;
        }
        let modifiers = event.modifiers;
        let solo = modifiers.alt || !self.models.stage.read(cx).linking;
        match self.target(event.position, &board, cx) {
            Target::Clip { lane, clip } | Target::Trim { lane, clip, .. }
                if tool == Tool::Blade =>
            {
                let clip = &board.lanes[lane].clips[clip];
                let frame = self
                    .scale(cx)
                    .frame(self.local(event.position, cx).0)
                    .round();
                let plan = blade(&board, clip.id(), frame, solo);
                self.models
                    .session
                    .update(cx, |session, cx| session.edit(plan, window, cx));
            }
            Target::Clip { lane, clip } => {
                let id = board.lanes[lane].clips[clip].item.id.clone();
                self.press_clip(&board, id, event, solo, cx);
            }
            Target::Trim { lane, clip, edge } => {
                let clip = &board.lanes[lane].clips[clip];
                let id = clip.item.id.clone();
                self.models.session.update(cx, |session, cx| {
                    session.select(&id, Pick::Only, solo, cx);
                });
                let own = match edge {
                    Edge::Start => clip.start,
                    Edge::End => clip.end(),
                };
                let snap = self
                    .snap(&board, std::slice::from_ref(&id), cx)
                    .without_frame(own);
                self.drag = Some(Drag::new(
                    Kind::Trim { id, edge },
                    from,
                    event.position,
                    snap,
                ));
            }
            Target::Empty { .. } => {
                let adds = modifiers.shift || modifiers.platform;
                let before = match adds {
                    true => self.models.session.read(cx).selected.clone(),
                    false => Vec::new(),
                };
                let kind = Kind::Marquee { before };
                self.drag = Some(Drag::new(kind, from, event.position, Snap::off()));
            }
        }
        cx.notify();
    }

    fn press_clip(
        &mut self,
        board: &Board,
        id: Id,
        event: &MouseDownEvent,
        solo: bool,
        cx: &mut Context<Self>,
    ) {
        let session = self.models.session.clone();
        let was_selected = session.read(cx).selected.contains(&id);
        let how = match (event.modifiers.shift, event.modifiers.platform) {
            (true, _) => Pick::Range,
            (_, true) => Pick::Toggle,
            _ => Pick::Only,
        };
        if how != Pick::Only || !was_selected {
            session.update(cx, |session, cx| session.select(&id, how, solo, cx));
        }
        if how == Pick::Toggle && was_selected {
            return;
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
        let snap = self.snap(board, &ids, cx);
        let mut drag = Drag::new(Kind::Move { ids }, from, event.position, snap);
        drag.picks = (how == Pick::Only && was_selected).then_some(id);
        self.drag = Some(drag);
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.content(event.position, cx);
        let Some(board) = self.board(cx) else { return };
        let (rows, scale) = (self.rows(&board, cx), self.scale(cx));
        let linking = self.models.stage.read(cx).linking;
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
            drag.plan = drag.plan_for(&board, &rows, &scale, &event.modifiers, linking);
            let plan = drag.good_plan();
            self.models
                .session
                .update(cx, |session, cx| session.preview(plan, cx));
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
        cx.notify();
        let session = self.models.session.clone();
        if drag.is_real {
            if let Some(plan) = drag.plan {
                session.update(cx, |session, cx| session.edit(plan, window, cx));
            }
            return;
        }
        if let Some(id) = &drag.picks {
            let solo = event.modifiers.alt || !self.models.stage.read(cx).linking;
            session.update(cx, |session, cx| session.select(id, Pick::Only, solo, cx));
        }
        if matches!(drag.kind, Kind::Marquee { .. }) {
            self.click_space(event, cx);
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
        let was_dragging = self.drag.take().is_some();
        if was_dragging {
            self.models
                .session
                .update(cx, |session, cx| session.preview(None, cx));
            cx.notify();
        }
        was_dragging
    }

    fn open_menu(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board(cx) else { return };
        let session = self.models.session.clone();
        match self.target(event.position, &board, cx) {
            Target::Clip { lane, clip } | Target::Trim { lane, clip, .. } => {
                let id = board.lanes[lane].clips[clip].item.id.clone();
                if !session.read(cx).selected.contains(&id) {
                    session.update(cx, |session, cx| session.select(&id, Pick::Only, false, cx));
                }
            }
            Target::Empty { lane } => {
                let frame = self.scale(cx).frame(self.local(event.position, cx).0);
                let gap = lane.and_then(|lane| board.gap_at(lane, frame));
                session.update(cx, |session, cx| session.set_gap(gap, cx));
            }
        }
        let entries = crate::commands::timeline_menu(&self.models, cx);
        Popups::menu_at(event.position, entries, window, cx);
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(16.0));
        let (across, down) = (f32::from(delta.x), f32::from(delta.y));
        let Some(board) = self.board(cx) else { return };
        let lanes = self.rows(&board, cx).total();
        let x = self.local(event.position, cx).0;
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
        let target = target.filter(|target| !matches!(target, Target::Empty { .. }));
        if target != self.hover {
            self.hover = target;
            cx.notify();
        }
    }

    fn cursor(&self, cx: &App) -> CursorStyle {
        if let Some(drag) = &self.drag {
            return match drag.kind {
                Kind::Trim { .. } => CursorStyle::ResizeLeftRight,
                Kind::Marquee { .. } => CursorStyle::Arrow,
                Kind::Move { .. } if !drag.is_real => CursorStyle::PointingHand,
                _ => CursorStyle::ClosedHand,
            };
        }
        match (self.models.stage.read(cx).tool, &self.hover) {
            (Tool::Hand, _) => CursorStyle::OpenHand,
            (Tool::Blade, _) => CursorStyle::Crosshair,
            (_, Some(Target::Trim { .. })) => CursorStyle::ResizeLeftRight,
            (_, Some(_)) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        }
    }

    fn import(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(window.mouse_position(), cx);
        let frame = self.scale(cx).frame(at.0).round();
        let lane = self.board(cx).and_then(|board| {
            let lane = self.rows(&board, cx).at(at.1)?;
            Some(board.lanes[lane].track.id.clone())
        });
        let import = Import {
            paths: paths
                .paths()
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
            drop: Some(DropPlace { frame, track: lane }),
        };
        import_files(&self.models, import, window, cx);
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
        let gap = session.gap.clone();
        let rows = self.rows(&board, cx);
        let stage = self.models.stage.read(cx);
        let (scale, scroll_y) = (stage.scale(), stage.scroll_y);
        let marks = (stage.mark_in, stage.mark_out);
        self.paint_marks(area, &scale, marks, board.end, window);
        let scene = Scene {
            board: &board,
            rows: &rows,
            scale,
            scroll_y,
            selected: &selected,
            pictures: &self.models.pictures.clone(),
            lifted: self.drag.as_ref().map_or(&[], Drag::dragged),
        };
        self.painted.set(scene.paint(area, window, cx));
        if let Some(gap) = gap {
            let lane = board.lanes.iter().position(|lane| lane.id() == gap.track);
            let place = clip_box(
                rows.get(lane.unwrap_or(0)),
                &scale,
                gap.from,
                gap.to - gap.from,
            );
            let bounds = placed(area, place, scroll_y);
            window.paint_quad(
                outline(bounds, theme::ACCENT, BorderStyle::Dashed).corner_radii(px(4.0)),
            );
            let length = crate::number::seconds((gap.to - gap.from) / board.fps);
            if bounds.size.width > px(44.0) {
                let at = bounds.center() - point(px(14.0), px(7.0));
                label(
                    &length.into(),
                    at,
                    11.0,
                    theme::MEDIUM,
                    theme::TEXT_2,
                    window,
                    cx,
                );
            }
        }
        self.paint_edge(area, &board, &rows, &scale, scroll_y, window);
        self.paint_drag(area, &kept, &rows, &scale, scroll_y, window, cx);
    }

    fn paint_marks(
        &self,
        area: Bounds<Pixels>,
        scale: &Scale,
        marks: (Option<f64>, Option<f64>),
        end: f64,
        window: &mut Window,
    ) {
        if marks == (None, None) {
            return;
        }
        let (from, to) = (marks.0.unwrap_or(0.0), marks.1.unwrap_or(end));
        let (left, right) = (scale.x(from).max(0.0), scale.x(to));
        let wash = Bounds::new(
            area.origin + point(px(left), px(0.0)),
            size(px((right - left).max(0.0)), area.size.height),
        );
        window.paint_quad(fill(wash.intersect(&area), theme::faded(0x4a9eff, 0.05)));
    }

    /// The bar on the edge under the pointer, or the one being trimmed.
    fn paint_edge(
        &self,
        area: Bounds<Pixels>,
        board: &Board,
        rows: &Rows,
        scale: &Scale,
        scroll_y: f32,
        window: &mut Window,
    ) {
        let held = self.drag.as_ref().and_then(|drag| match &drag.kind {
            Kind::Trim { id, edge } => {
                let at = board.find(id)?;
                Some((at.lane, at.clip, *edge, drag.is_stopped(board, scale)))
            }
            _ => None,
        });
        let hovered = match &self.hover {
            Some(Target::Trim { lane, clip, edge }) if self.drag.is_none() => {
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
        let place = clip_box(rows.get(lane), scale, clip.start, clip.duration);
        let bounds = placed(area, place, scroll_y);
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

    #[allow(clippy::too_many_arguments)]
    fn paint_drag(
        &self,
        area: Bounds<Pixels>,
        kept: &Board,
        rows: &Rows,
        scale: &Scale,
        scroll_y: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(drag) = self.drag.as_ref().filter(|drag| drag.is_real) else {
            return;
        };
        if let Kind::Marquee { .. } = drag.kind {
            let bounds = placed(area, drag.area(scale), scroll_y);
            window.paint_quad(fill(bounds, theme::faded(0x4a9eff, 0.1)).corner_radii(px(2.0)));
            window.paint_quad(outline(bounds, theme::ACCENT, BorderStyle::Solid));
        }
        let plan = drag.good_plan();
        if let Some(lane) = plan.and_then(|plan| plan.new_lane.as_ref()) {
            let height = 28.0;
            let top = match lane.index {
                0 => 0.0,
                _ => rows.total(),
            };
            let place = clip_box((top, height), scale, lane.start, lane.duration);
            let bounds = placed(area, place, scroll_y);
            window.paint_quad(fill(bounds, theme::faded(0x4a9eff, 0.12)).corner_radii(px(4.0)));
            window.paint_quad(
                outline(bounds, theme::ACCENT, BorderStyle::Dashed).corner_radii(px(4.0)),
            );
        }
        if let Some(frame) = plan.and_then(|plan| plan.snapped) {
            let line = Bounds::new(
                point(area.left() + px(scale.x(frame)), area.top()),
                size(px(1.0), area.size.height),
            );
            window.paint_quad(fill(line, theme::ACCENT));
        }
        if let Some(note) = drag.note(kept) {
            paint_note(&note, drag.pointer, area, window, cx);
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
            let inside = over.is_hovered(window).then_some(event.position);
            view.update(cx, |this, cx| match this.drag.is_some() {
                true => this.drag_to(event, window, cx),
                false => this.hover(inside, cx),
            });
        });
        let view = this.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                view.update(cx, |this, cx| this.release(event, window, cx));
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
                    for clip in &board.lanes[index].clips {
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

/// "The lighthouse, clip, 10.6 to 14.0 seconds, linked".
fn spoken(board: &Board, clip: &Clip) -> String {
    let at = |frame: f64| format!("{:.1}", frame / board.fps);
    let linked = match board.mates(clip.id()).is_empty() {
        true => "",
        false => ", linked",
    };
    let (kind, from, to) = (clip.kind.name(), at(clip.start), at(clip.end()));
    format!("{}, {kind}, {from} to {to} seconds{linked}", clip.name)
}

fn placed(area: Bounds<Pixels>, place: super::geometry::Box, scroll_y: f32) -> Bounds<Pixels> {
    Bounds::new(
        area.origin + point(px(place.x), px(place.y - scroll_y)),
        size(px(place.w), px(place.h)),
    )
}

fn paint_note(
    note: &Note,
    pointer: Point<Pixels>,
    area: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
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
    let left = (pointer.x + px(14.0)).min(area.right() - width - px(8.0));
    let top = (pointer.y + px(16.0)).min(area.bottom() - px(28.0));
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

pub fn import_files(models: &Models, import: Import, window: &mut Window, cx: &mut App) {
    let count = import.paths.len();
    let answer = call::<MediaImport>(&models.session.read(cx).client, import);
    models.session.update(cx, |_, cx| {
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |_, window, cx| match answer {
                Ok(_) if count == 1 => Session::say("Bringing in 1 file", window, cx),
                Ok(_) => Session::say(format!("Bringing in {count} files"), window, cx),
                Err(refusal) => Session::say(refusal.message, window, cx),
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
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.import(paths, window, cx);
            }))
            .child(body.absolute().size_full().into_any())
            .children(self.readable(cx))
    }
}
