//! The lanes with the clips, and everything the pointer does on them.

mod arrived;
mod blade;
mod cursor;
mod files;
mod holds;
mod keys;
mod menus;
mod pointer;
mod readable;
mod skim;
mod taken;
mod wheel;
mod zooms;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext as _, Bounds, Context, DispatchPhase, DragMoveEvent, Element as _, Entity,
    ExternalPaths, FocusHandle, Hitbox, HitboxBehavior, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, PinchEvent, Pixels, Point, Render, Role, ScrollEvent,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use uncut_model::Id;

use super::board::Board;
use super::drag::Drag;
use super::element_rows::ElementRows;
use super::geometry::{Edge, Rows, Scale, Target};
use super::heard::{Heard, beats_at};
use super::incoming::{EffectDrag, Incoming, MediaDrag, NewDrag, SoundDrag, What};
use super::key_lanes::KeyLanes;
use super::overlay::Overlay;
use super::paint::Scene;
use super::plan::{Snap, pull};
use crate::desk::Models;
use crate::host::Rect;
use crate::preferences::preferences;
use crate::session::Pick;
use crate::shell::link_of;
use crate::stage::Tool;
use crate::theme;
use blade::Cut;
pub use files::{import_files, import_from_this_mac, names_of};

/// The playhead's cap lies in the ruler, this far above the lanes.
pub const CAP_ABOVE: f32 = 17.0;

pub struct Lanes {
    pub(super) models: Models,
    pub(super) heard: Heard,
    elements: Entity<ElementRows>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
    /// The preview shows the frame under the pointer because of the lanes.
    skims: bool,
    /// Where the button last went down.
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
        let hover = self.hover.as_ref().filter(|_| self.drag.is_none());
        let picked_zoom = self.models.stage.read(cx).picked_zoom.clone();
        over.zooms(&board, picked_zoom.as_ref(), hover, window, cx);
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
