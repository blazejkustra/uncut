//! The main track as a strip under the viewer, in the Chat view.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    Bounds, Context, DispatchPhase, HitboxBehavior, InteractiveElement as _, IntoElement,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use uncut_core::plan::BeatMap;

use super::geometry::{Rows, Scale, ZoomRange};
use super::heard::Curves;
use super::paint::{Blocks, Scene};
use crate::desk::Models;
use crate::host::Rect;
use crate::layout::{STRIP, ViewKind};
use crate::parts::go_home;
use crate::theme;

const SIDE: f32 = 12.0;

pub struct Strip {
    models: Models,
    is_held: Rc<Cell<bool>>,
}

impl Strip {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.popups, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            is_held: Rc::default(),
        }
    }

    fn scale(&self, area: Bounds<Pixels>, cx: &gpui::App) -> Scale {
        let end = self.models.transport.read(cx).end();
        Scale {
            per_frame: ZoomRange::new(end, area.size.width.into()).fit,
            scroll: 0.0,
        }
    }

    fn place_playhead(&self, area: Bounds<Pixels>, cx: &mut Context<Self>) {
        let scale = self.scale(area, cx);
        let clip = Rect {
            x: area.left().into(),
            y: area.top().into(),
            w: area.size.width.into(),
            h: area.size.height.into(),
        };
        let is_covered = self.models.popups.read(cx).is_open();
        let place = (!is_covered).then_some((clip.x, scale.per_frame, clip));
        self.models
            .transport
            .update(cx, |transport, _| transport.place_playhead(place));
    }

    fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.models.session.read(cx).board() else {
            return;
        };
        let main = board.main();
        let heights = (0..board.lanes.len()).map(|lane| match Some(lane) == main {
            true => f32::from(area.size.height),
            false => 0.0,
        });
        let scene = Scene {
            board: &board,
            rows: &Rows::new(heights),
            scale: self.scale(area, cx),
            scroll_y: 0.0,
            selected: &HashSet::new(),
            pictures: &self.models.pictures.clone(),
            lifted: &[],
            beats: &BeatMap::default(),
            curves: &Curves::default(),
            blocks: &Blocks::default(),
        };
        scene.paint(area, window, cx);
    }

    fn seek(&self, x: Pixels, area: Bounds<Pixels>, is_drag: bool, cx: &mut Context<Self>) {
        let frame = self.scale(area, cx).frame((x - area.left()).into());
        self.models
            .transport
            .update(cx, |transport, cx| match is_drag {
                true => transport.scrub(frame, cx),
                false => transport.seek(frame, cx),
            });
    }
}

impl Render for Strip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (measured, this, held) = (cx.entity(), cx.entity(), self.is_held.clone());
        let body = canvas(
            move |area, window, cx| {
                measured.update(cx, |this, cx| this.place_playhead(area, cx));
                window.insert_hitbox(area, HitboxBehavior::Normal)
            },
            move |area, hitbox, window, cx| {
                this.update(cx, |this, cx| this.paint(area, window, cx));
                let (view, pressed) = (this.clone(), held.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                        return;
                    }
                    window.prevent_default();
                    go_home(window, cx);
                    if event.click_count == 2 {
                        let desk = view.read(cx).models.desk.clone();
                        desk.update(cx, |desk, cx| desk.show(ViewKind::Edit, false, window, cx));
                        return;
                    }
                    pressed.set(true);
                    view.update(cx, |this, cx| this.seek(event.position.x, area, false, cx));
                });
                let (view, moved) = (this.clone(), held.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && moved.get() {
                        view.update(cx, |this, cx| this.seek(event.position.x, area, true, cx));
                    }
                });
                let view = this.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    if held.replace(false) {
                        let transport = view.read(cx).models.transport.clone();
                        transport.update(cx, |transport, cx| transport.end_scrub(cx));
                    }
                });
            },
        );
        div()
            .id("strip")
            .role(Role::Group)
            .aria_label("Timeline strip")
            .size_full()
            .h(px(STRIP))
            .px(px(SIDE))
            .bg(theme::PANEL)
            .border_t_1()
            .border_color(theme::HAIRLINE)
            .cursor_pointer()
            .child(body.size_full())
    }
}
