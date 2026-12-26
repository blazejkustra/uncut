use std::rc::Rc;

use gpui::{
    AccessibleAction, App, Bounds, CursorStyle, DispatchPhase, ElementId, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point, px, size,
};

use super::ring;
use crate::theme;

type OnSlide = Rc<dyn Fn(f64, &mut Window, &mut App)>;
type OnRest = Rc<dyn Fn(&mut Window, &mut App)>;

const KNOB: f32 = 12.0;

/// A value from 0 to 1.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    name: SharedString,
    value: f64,
    width: f32,
    on_slide: OnSlide,
    on_rest: OnRest,
}

impl Slider {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        value: f64,
        width: f32,
        on_slide: impl Fn(f64, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            value: value.clamp(0.0, 1.0),
            width,
            on_slide: Rc::new(on_slide),
            on_rest: Rc::new(|_, _| ()),
        }
    }

    /// Runs once the knob is let go, and after each step with the keyboard.
    pub fn on_rest(mut self, rest: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_rest = Rc::new(rest);
        self
    }
}

fn value_at(bounds: Bounds<Pixels>, x: Pixels) -> f64 {
    let run = bounds.size.width - px(KNOB);
    f64::from((x - bounds.left() - px(KNOB / 2.0)) / run).clamp(0.0, 1.0)
}

fn paint(bounds: Bounds<Pixels>, value: f64, window: &mut Window) {
    let run = bounds.size.width - px(KNOB);
    let knob = bounds.left() + px(KNOB / 2.0) + run * value as f32;
    let middle = bounds.center().y;
    let track = |from: Pixels, to: Pixels| {
        Bounds::new(
            point(from, middle - px(1.0)),
            size((to - from).max(px(0.0)), px(2.0)),
        )
    };
    let (left, right) = (
        bounds.left() + px(KNOB / 2.0),
        bounds.right() - px(KNOB / 2.0),
    );
    window.paint_quad(fill(track(left, right), theme::faded(0xffffff, 0.18)).corner_radii(px(1.0)));
    window.paint_quad(fill(track(left, knob), theme::TEXT_2).corner_radii(px(1.0)));
    let ball = Bounds::centered_at(point(knob, middle), size(px(KNOB), px(KNOB)));
    window.paint_quad(fill(ball, theme::TEXT).corner_radii(px(KNOB / 2.0)));
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let held = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let value = self.value;
        let step = {
            let (slide, rest) = (self.on_slide.clone(), self.on_rest.clone());
            move |by: f64, window: &mut Window, cx: &mut App| {
                slide((value + by).clamp(0.0, 1.0), window, cx);
                rest(window, cx);
            }
        };
        let (more, less, keys) = (step.clone(), step.clone(), step);
        let (slide, rest) = (self.on_slide, self.on_rest);
        let rail = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                paint(bounds, value, window);
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                let (press, pressed) = (slide.clone(), held.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let is_here = phase == DispatchPhase::Bubble && hitbox.is_hovered(window);
                    if is_here && event.button == MouseButton::Left {
                        window.prevent_default();
                        cx.stop_propagation();
                        pressed.update(cx, |held, _| *held = true);
                        press(value_at(bounds, event.position.x), window, cx);
                    }
                });
                let moved = held.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && *moved.read(cx) {
                        slide(value_at(bounds, event.position.x), window, cx);
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, window, cx| {
                    if *held.read(cx) {
                        held.update(cx, |held, _| *held = false);
                        rest(window, cx);
                    }
                });
            },
        );
        div()
            .id(self.id)
            .role(Role::Slider)
            .aria_label(self.name)
            .aria_numeric_value((value * 100.0).round())
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(100.0)
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                more(0.05, window, cx);
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                less(-0.05, window, cx);
            })
            .tab_index(0)
            .rounded(theme::RADIUS_CONTROL)
            .focus_visible(ring)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let by = match event.keystroke.key.as_str() {
                    "left" | "down" => -0.05,
                    "right" | "up" => 0.05,
                    _ => return,
                };
                cx.stop_propagation();
                keys(by, window, cx);
            })
            .flex_none()
            .w(px(self.width))
            .h(px(24.0))
            .child(rail.size_full())
    }
}
