//! The strip of the whole media and what the pointer does on it.

use std::collections::HashSet;

use gpui::{
    App, BorderStyle, Bounds, Context, CursorStyle, DispatchPhase, Element as _, Hitbox,
    HitboxBehavior, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, PinchEvent, Pixels, Role, ScrollEvent,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, outline, point, px,
    size,
};
use uncut_core::plan::BeatMap;

use super::look::StripLook;
use super::{Place, Slip};
use crate::number;
use crate::theme;
use crate::timeline::geometry::{Rows, Scale};
use crate::timeline::heard::Curves;
use crate::timeline::paint::{Blocks, Scene};

const FILM: f32 = 56.0;
const WAVE: f32 = 48.0;
const LEAST_WINDOW: Pixels = px(4.0);
/// What doesn't play lies under this.
const SHADE: f32 = 0.55;

impl Slip {
    pub(super) fn strip(&self, place: &Place, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (measured, painted) = (cx.entity(), cx.entity());
        let fps = self.board(cx).map_or(30.0, |board| board.fps);
        let at = |frame: f64| number::timecode_text(frame, fps);
        let (from, to) = (place.span.start, place.span.start + place.span.length);
        let place = place.clone();
        let body = canvas(
            move |bounds, window, cx| {
                measured.update(cx, |this, cx| this.measure(bounds, cx));
                window.insert_hitbox(bounds, HitboxBehavior::BlockMouse)
            },
            move |bounds, hitbox, window, cx| {
                painted.update(cx, |this, cx| {
                    this.paint_strip(&place, bounds, window, cx);
                    this.hear_pointer(&place, &hitbox, window, cx);
                });
            },
        );
        div()
            .id("slip-strip")
            .role(Role::Slider)
            .aria_label("Part of the media that plays")
            .aria_value(format!("{} to {}", at(from), at(to)))
            .flex_none()
            .w_full()
            .h(px(self.strip_height()))
            .rounded(theme::RADIUS_CONTROL)
            .overflow_hidden()
            .bg(theme::LANE)
            .child(body.size_full().into_any())
    }

    fn lanes(&self) -> Rows {
        let Some(opened) = &self.opened else {
            return Rows::default();
        };
        let has = |lane: usize| !opened.film.lanes[lane].clips.is_empty();
        Rows::new([
            if has(0) { FILM } else { 0.0 },
            match (has(0), has(1)) {
                (true, true) => WAVE,
                (false, true) => FILM + WAVE,
                _ => 0.0,
            },
        ])
    }

    fn strip_height(&self) -> f32 {
        self.lanes().total()
    }

    fn measure(&mut self, bounds: Bounds<Pixels>, cx: &App) {
        let width = f64::from(bounds.size.width);
        let Some(place) = self.place(cx) else { return };
        let Some(opened) = &mut self.opened else {
            return;
        };
        match &mut opened.look {
            None => opened.look = Some(StripLook::open(place.span, width)),
            Some(look) if look.width != width => look.resize(place.span, width),
            Some(_) => {}
        }
    }

    fn scale(&self) -> Option<Scale> {
        Some(self.opened.as_ref()?.look?.scale())
    }

    fn paint_strip(
        &self,
        place: &Place,
        area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(opened), Some(scale)) = (&self.opened, self.scale()) else {
            return;
        };
        let scene = Scene {
            board: &opened.film,
            rows: &self.lanes(),
            scale,
            scroll_y: 0.0,
            selected: &HashSet::new(),
            pictures: &self.pictures.clone(),
            lifted: &[],
            beats: &BeatMap::default(),
            curves: &Curves::default(),
            blocks: &Blocks::default(),
        };
        scene.paint(area, window, cx);
        let across = |from: f64, to: f64| {
            let (left, right) = (px(scale.x(from)), px(scale.x(to)));
            Bounds::new(
                point(area.left() + left, area.top()),
                size((right - left).max(LEAST_WINDOW), area.size.height),
            )
        };
        let span = place.span;
        let plays = across(span.start, span.start + span.length);
        let shade = theme::faded(0x000000, SHADE);
        let left = Bounds::from_corners(area.origin, point(plays.left(), area.bottom()));
        let right = Bounds::from_corners(point(plays.right(), area.top()), area.bottom_right());
        for side in [left, right] {
            if side.size.width > px(0.0) {
                window.paint_quad(fill(side.intersect(&area), shade));
            }
        }
        if place.from != span.start {
            let was = across(place.from, place.from + span.length);
            let ring = outline(was, theme::TEXT_3, BorderStyle::Dashed);
            window.paint_quad(ring.corner_radii(theme::RADIUS_CLIP));
        }
        let ring = outline(plays, theme::ACCENT, BorderStyle::Solid);
        window.paint_quad(ring.border_widths(px(2.0)).corner_radii(theme::RADIUS_CLIP));
    }

    fn hear_pointer(
        &self,
        place: &Place,
        hitbox: &Hitbox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_held = self.opened.as_ref().is_some_and(|it| it.grip.is_some());
        let cursor = match (place.problem.is_some(), is_held) {
            (true, _) => CursorStyle::OperationNotAllowed,
            (false, true) => CursorStyle::ClosedHand,
            (false, false) => CursorStyle::ResizeLeftRight,
        };
        window.set_cursor_style(cursor, hitbox);
        let area = hitbox.bounds;
        let (view, over) = (cx.entity(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let is_mine = phase == DispatchPhase::Bubble && event.button == MouseButton::Left;
            if is_mine && over.is_hovered(window) {
                window.prevent_default();
                cx.stop_propagation();
                let x = event.position.x - area.left();
                view.update(cx, |this, cx| this.take_hold(x, cx));
            }
        });
        if is_held {
            let view = cx.entity();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let x = event.position.x - area.left();
                    view.update(cx, |this, cx| this.pull(x, cx));
                }
            });
            let view = cx.entity();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    view.update(cx, |this, cx| {
                        this.end();
                        cx.notify();
                    });
                }
            });
        }
        let (view, over) = (cx.entity(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && over.should_handle_scroll(window) {
                cx.stop_propagation();
                view.update(cx, |this, cx| this.wheel(event, area, cx));
            }
        });
        let (view, over) = (cx.entity(), hitbox.clone());
        window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && over.is_hovered(window) {
                let factor = 1.0 / f64::from(1.0 + event.delta).clamp(0.5, 2.0);
                let x = f64::from(event.position.x - area.left());
                view.update(cx, |this, cx| this.zoom_at(factor, x, cx));
            }
        });
    }

    fn frame_at(&self, x: Pixels) -> Option<f64> {
        Some(self.scale()?.frame(x.into()))
    }

    /// Grabs the window where it is pressed, or brings its middle to a press beside it.
    fn take_hold(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let (Some(frame), Some(place)) = (self.frame_at(x), self.place(cx)) else {
            return;
        };
        if place.problem.is_some() {
            return;
        }
        self.begin();
        let span = place.span;
        if !(span.start..=span.start + span.length).contains(&frame) {
            self.go_to(frame - span.length / 2.0, cx);
        }
        let start = self.place(cx).map_or(span.start, |place| place.span.start);
        if let Some(opened) = &mut self.opened {
            opened.grip = Some(frame - start);
        }
        cx.notify();
    }

    fn pull(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let grip = self.opened.as_ref().and_then(|opened| opened.grip);
        if let Some((frame, grip)) = self.frame_at(x).zip(grip) {
            self.go_to(frame - grip, cx);
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, area: Bounds<Pixels>, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(16.0));
        let (across, down) = (f64::from(delta.x), f64::from(delta.y));
        if event.modifiers.platform {
            let factor = (-down.clamp(-200.0, 200.0) * 0.006).exp();
            self.zoom_at(factor, f64::from(event.position.x - area.left()), cx);
            return;
        }
        let by = if across == 0.0 { down } else { across };
        self.change_look(|look, place| look.scroll_by(place.span, -by), cx);
    }

    fn zoom_at(&mut self, factor: f64, x: f64, cx: &mut Context<Self>) {
        self.change_look(|look, place| look.zoom_at(place.span, factor, x), cx);
    }

    pub(super) fn change_look(
        &mut self,
        change: impl FnOnce(&mut StripLook, &Place),
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.place(cx) else { return };
        let look = self.opened.as_mut().and_then(|opened| opened.look.as_mut());
        if let Some(look) = look {
            change(look, &place);
            cx.notify();
        }
    }
}
