//! A box drawn on the picture, around the object that an item will follow.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point, px, size,
};
use uncut_protocol::DrawnBox;

use super::area::{frame_of, plate, sorted};
use super::pointed::PictureArea;
use crate::desk::Models;
use crate::parts::{Look as _, words};
use crate::theme;

/// A shorter pull is a click.
const LEAST: f64 = 6.0;

pub struct FollowPick {
    models: Models,
    picture: PictureArea,
    /// Where this view starts in the window.
    origin: Rc<Cell<Point<Pixels>>>,
    focus: FocusHandle,
    drawn: Option<(Point<Pixels>, Point<Pixels>)>,
    is_on: bool,
}

impl FollowPick {
    pub fn new(models: Models, picture: PictureArea, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.seen, |this, seen, cx| {
            let is_on = seen.read(cx).picking.is_some();
            if this.is_on != is_on {
                this.is_on = is_on;
                this.drawn = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            models,
            picture,
            origin: Rc::default(),
            focus: cx.focus_handle(),
            drawn: None,
            is_on: false,
        }
    }

    /// What was drawn in the window, cut to the picture.
    fn on_picture(&self) -> Option<(f64, f64, f64, f64)> {
        let (from, to) = self.drawn?;
        let shown = self.picture.get()?;
        let across = |x: Pixels| f64::from(x).clamp(shown.x, shown.x + shown.w);
        let down = |y: Pixels| f64::from(y).clamp(shown.y, shown.y + shown.h);
        let (left, right) = sorted(across(from.x), across(to.x));
        let (top, bottom) = sorted(down(from.y), down(to.y));
        Some((left, top, right - left, bottom - top))
    }

    fn end(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some((from, _)) = self.drawn else {
            return;
        };
        self.drawn = Some((from, event.position));
        let area = self.on_picture();
        let area = area.filter(|(_, _, w, h)| *w >= LEAST && *h >= LEAST);
        self.drawn = None;
        cx.notify();
        let transport = self.models.transport.read(cx);
        let canvas = transport
            .timeline()
            .map(|timeline| timeline.project().canvas.width);
        let shown = self.picture.get().filter(|shown| shown.w > 0.0);
        let (Some((left, top, w, h)), Some(shown), Some(canvas)) = (area, shown, canvas) else {
            return;
        };
        let scale = canvas / shown.w;
        let area = DrawnBox {
            x: (left - shown.x) * scale,
            y: (top - shown.y) * scale,
            w: w * scale,
            h: h * scale,
        };
        let frame = transport.frame().floor();
        let seen = self.models.seen.clone();
        cx.defer(move |cx| {
            seen.update(cx, |seen, cx| {
                if let Some(picking) = seen.picking.clone() {
                    seen.pick(None, cx);
                    seen.track(picking, frame, area, cx);
                }
            });
        });
    }

    fn step_back(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key != "escape" {
            return;
        }
        cx.stop_propagation();
        if self.drawn.take().is_some() {
            cx.notify();
            return;
        }
        let seen = self.models.seen.clone();
        cx.defer(move |cx| seen.update(cx, |seen, cx| seen.pick(None, cx)));
    }

    fn catcher(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        let hint = "Draw a box around the object to follow. Esc leaves.";
        let hint = div()
            .absolute()
            .top(px(12.0))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(plate().child(words(hint, theme::SMALL, theme::TEXT)));
        let bounds = self.on_picture().map(|(x, y, w, h)| {
            let corner = point(px(x as f32), px(y as f32)) - self.origin.get();
            Bounds::new(corner, size(px(w as f32), px(h as f32)))
        });
        div()
            .id("follow-pick")
            .role(Role::Group)
            .aria_label("Draw a box around the object")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .occlude()
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.drawn = Some((event.position, event.position));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((_, to)) = &mut this.drawn {
                    *to = event.position;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.end(event, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.end(event, cx)),
            )
            .on_key_down(cx.listener(|this, event, _, cx| this.step_back(event, cx)))
            .children(self.drawn.is_none().then_some(hint))
            .children(bounds.map(frame_of))
            .into_any_element()
    }
}

impl Render for FollowPick {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin = self.origin.clone();
        let measure = canvas(
            move |bounds, _, _| origin.set(bounds.origin),
            |_, (), _, _| (),
        );
        if !self.is_on && self.focus.is_focused(window) {
            let home = self.models.popups.read(cx).home.clone();
            window.focus(&home, cx);
        }
        let catcher = self.is_on.then(|| self.catcher(window, cx));
        div()
            .absolute()
            .inset_0()
            .type_size(theme::BODY)
            .child(measure.absolute().inset_0().size_full())
            .children(catcher)
    }
}
