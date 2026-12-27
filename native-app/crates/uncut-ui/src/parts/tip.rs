use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Anchor, AnyView, App, AppContext as _, Bounds, Context, Empty, Global, IntoElement,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point, Render, SharedString,
    Styled as _, Window, anchored, canvas, div, point, px, size,
};

use super::{Look as _, words};
use crate::theme;

/// The pointer covers this much below itself.
const POINTER: f32 = 18.0;
const GAP: f32 = 6.0;
const MOST: f32 = 260.0;

/// Where the pointer pressed last, until it goes somewhere else. What was just used needs no name,
/// and a menu that opened there no tooltip over it.
#[derive(Default)]
struct Pressed(Option<Point<Pixels>>);

impl Global for Pressed {}

const ELSEWHERE: f64 = 24.0;

/// Takes notice of the presses in a window.
pub fn watch_presses() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, (), window, _| {
            window.on_mouse_event(|event: &MouseDownEvent, phase, _, cx| {
                if phase.capture() {
                    cx.set_global(Pressed(Some(event.position)));
                }
            });
            window.on_mouse_event(|event: &MouseMoveEvent, phase, _, cx| {
                let pressed = cx.try_global::<Pressed>().and_then(|it| it.0);
                let is_elsewhere =
                    pressed.is_some_and(|at| (event.position - at).magnitude() > ELSEWHERE);
                if phase.capture() && is_elsewhere {
                    cx.set_global(Pressed(None));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// The name of a control, its key, and why it can't be used. It never covers the control.
pub struct Tip {
    name: SharedString,
    key: SharedString,
    reason: Option<SharedString>,
    over: Bounds<Pixels>,
}

impl Tip {
    /// Under the pointer.
    pub fn view(
        name: SharedString,
        key: SharedString,
        reason: Option<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        Self::shown(None, name, key, reason)
    }

    /// Under the control that lies in `place`.
    pub fn under(
        place: Rc<Cell<Bounds<Pixels>>>,
        name: SharedString,
        key: SharedString,
        reason: Option<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        Self::shown(Some(place), name, key, reason)
    }

    fn shown(
        place: Option<Rc<Cell<Bounds<Pixels>>>>,
        name: SharedString,
        key: SharedString,
        reason: Option<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |window, cx| {
            if cx.try_global::<Pressed>().is_some_and(|it| it.0.is_some()) {
                return cx.new(|_| Empty).into();
            }
            let pointer = Bounds::centered_at(
                window.mouse_position(),
                size(px(0.0), px(2.0 * (POINTER - GAP))),
            );
            let tip = Self {
                name: name.clone(),
                key: key.clone(),
                reason: reason.clone(),
                over: place.as_ref().map_or(pointer, |place| place.get()),
            };
            cx.new(|_| tip).into()
        }
    }
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let key = (!self.key.is_empty())
            .then(|| words(self.key.clone(), theme::SMALL, theme::TEXT_2).flex_none());
        let line = div()
            .flex()
            .gap(px(8.0))
            .child(
                words(self.name.clone(), theme::SMALL, theme::TEXT)
                    .min_w_0()
                    .whitespace_normal(),
            )
            .children(key);
        let reason = self
            .reason
            .clone()
            .map(|reason| words(reason, theme::SMALL, theme::TEXT_2).whitespace_normal());
        let tip = div()
            .popover()
            .max_w(px(MOST))
            .rounded(theme::RADIUS_CONTROL)
            .px(px(8.0))
            .py(px(4.0))
            .when(reason.is_some(), |it| it.py(px(6.0)))
            .child(line)
            .children(reason);
        anchored()
            .attach(self.over, Anchor::BottomCenter)
            .anchor(Anchor::TopCenter)
            .offset(point(px(0.0), px(GAP)))
            .snap_to_window_with_margin(px(8.0))
            .child(tip)
    }
}
