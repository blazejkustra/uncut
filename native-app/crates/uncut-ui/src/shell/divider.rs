//! The lines between the panels: they drag, a double-click resets them, and the arrows move the
//! one that has the keyboard.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Context, CursorStyle, DispatchPhase, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Render, Role, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};

use crate::desk::Models;
use crate::layout::{Arrangement, Divider, Shape};
use crate::theme;

const GRIP: f32 = 7.0;
const STEP: f32 = 8.0;

pub struct Dividers {
    models: Models,
    held: Rc<Cell<Option<Held>>>,
}

#[derive(Clone, Copy)]
struct Held {
    divider: Divider,
    /// The size without the pointer's position.
    base: f32,
}

impl Divider {
    fn name(self) -> &'static str {
        match self {
            Self::Library => "Library width",
            Self::Inspector => "Inspector width",
            Self::Chat => "Chat width",
            Self::Timeline => "Timeline height",
        }
    }

    /// Whether moving right or down makes the panel larger.
    fn sign(self) -> f32 {
        match self {
            Self::Library => 1.0,
            Self::Inspector | Self::Chat | Self::Timeline => -1.0,
        }
    }

    fn size(self, shape: &Shape) -> f32 {
        match self {
            Self::Library => shape.library_width,
            Self::Inspector => shape.inspector_width,
            Self::Chat => shape.chat_width,
            Self::Timeline => shape.timeline_height,
        }
    }

    fn along(self, x: f32, y: f32) -> f32 {
        if self == Self::Timeline { y } else { x }
    }
}

impl Dividers {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            held: Rc::default(),
        }
    }

    fn walk(&self, divider: Divider, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let step = match (event.keystroke.key.as_str(), divider == Divider::Timeline) {
            ("left", false) | ("up", true) => -STEP,
            ("right", false) | ("down", true) => STEP,
            _ => return,
        };
        cx.stop_propagation();
        self.models.desk.update(cx, |desk, cx| {
            let size = divider.size(desk.shape()) + step * divider.sign();
            desk.resize(divider, size, cx);
        });
    }

    fn take(&self, divider: Divider, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if event.click_count == 2 {
            self.models
                .desk
                .update(cx, |desk, cx| desk.reset(divider, cx));
            return;
        }
        let at = divider.along(event.position.x.into(), event.position.y.into());
        let size = divider.size(self.models.desk.read(cx).shape());
        let base = size - at * divider.sign();
        self.held.set(Some(Held { divider, base }));
        cx.notify();
    }

    fn line(&self, divider: Divider, at: f32, cx: &mut Context<Self>) -> AnyElement {
        let is_level = divider == Divider::Timeline;
        let grip = div()
            .id(divider.name())
            .role(Role::Splitter)
            .aria_label(divider.name())
            .aria_value(format!(
                "{}",
                divider.size(self.models.desk.read(cx).shape())
            ))
            .tab_index(0)
            .absolute()
            .occlude()
            .focus_visible(|style| style.bg(theme::ACCENT))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, window, cx| {
                    window.prevent_default();
                    this.take(divider, event, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event, _, cx| this.walk(divider, event, cx)));
        let grip = match is_level {
            true => grip
                .left_0()
                .right_0()
                .top(px(at - GRIP / 2.0))
                .h(px(GRIP))
                .cursor(CursorStyle::ResizeUpDown),
            false => grip
                .top_0()
                .bottom_0()
                .left(px(at - GRIP / 2.0))
                .w(px(GRIP))
                .cursor(CursorStyle::ResizeLeftRight),
        };
        grip.into_any_element()
    }

    fn follow_pointer(&self) -> impl IntoElement + use<> {
        let (held, desk) = (self.held.clone(), self.models.desk.clone());
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let (moved, desk) = (held.clone(), desk.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    let Some(Held { divider, base }) = moved.get() else {
                        return;
                    };
                    if phase == DispatchPhase::Capture {
                        let at = divider.along(event.position.x.into(), event.position.y.into());
                        let size = base + at * divider.sign();
                        desk.update(cx, |desk, cx| desk.resize(divider, size, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| held.set(None));
            },
        )
        .absolute()
    }
}

impl Render for Dividers {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size: Arrangement = self
            .models
            .desk
            .update(cx, |desk, _| desk.arrangement(window));
        let view = window.viewport_size();
        let (width, height) = (f32::from(view.width), f32::from(view.height));
        let body = height - crate::layout::TITLE_BAR;
        let sides = body - if size.is_chat { 0.0 } else { size.timeline };
        let mut upright = Vec::new();
        let chat_left = width - size.chat;
        if size.library > 0.0 {
            upright.push(self.line(Divider::Library, size.library, cx));
        }
        if size.inspector > 0.0 {
            upright.push(self.line(Divider::Inspector, chat_left - size.inspector, cx));
        }
        if size.chat > 0.0 {
            upright.push(self.line(Divider::Chat, chat_left, cx));
        }
        let has_level = size.timeline > 0.0 && !size.is_chat;
        let level = has_level.then(|| self.line(Divider::Timeline, sides, cx));
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(sides))
                    .children(upright),
            )
            .children(level)
            .child(self.follow_pointer())
    }
}
