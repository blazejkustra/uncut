use std::rc::Rc;

use gpui::{
    AccessibleAction, App, Bounds, CursorStyle, DispatchPhase, ElementId, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point, px, size,
};

use super::{Change, hold, release_hold, ring};
use crate::theme;

type OnChange = Rc<dyn Fn(Change, &mut Window, &mut App)>;

const KNOB: f32 = 12.0;
/// The knob stays at the default this many points around it.
const PULL: f32 = 4.0;
/// Of the whole way, for one press of an arrow key at least.
const KEY_PART: f64 = 0.01;

/// A value between two ends. A drag is one change when the knob is let go.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    name: SharedString,
    shown: Option<SharedString>,
    rail: Rail,
    value: f64,
    width: Option<f32>,
    is_disabled: bool,
    on_change: OnChange,
}

#[derive(Clone, Copy)]
struct Rail {
    ends: (f64, f64),
    step: f64,
    default: Option<f64>,
}

impl Slider {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        ends: (f64, f64),
        value: f64,
        on_change: impl Fn(Change, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            shown: None,
            rail: Rail {
                ends,
                step: 0.0,
                default: None,
            },
            value,
            width: None,
            is_disabled: false,
            on_change: Rc::new(on_change),
        }
    }

    pub fn step(mut self, step: f64) -> Self {
        self.rail.step = step;
        self
    }

    /// Gets a tick, and the knob sticks to it.
    pub fn default_value(mut self, value: f64) -> Self {
        self.rail.default = Some(value);
        self
    }

    /// The value as it is written.
    pub fn shown(mut self, shown: impl Into<SharedString>) -> Self {
        self.shown = Some(shown.into());
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        self.is_disabled = is_disabled;
        self
    }

    /// Without it the slider fills the space it has.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
}

impl Rail {
    fn part(&self, value: f64) -> f32 {
        let (least, most) = self.ends;
        ((value - least) / (most - least)).clamp(0.0, 1.0) as f32
    }

    fn x(&self, bounds: Bounds<Pixels>, value: f64) -> Pixels {
        bounds.left() + px(KNOB / 2.0) + (bounds.size.width - px(KNOB)) * self.part(value)
    }

    fn limit(&self, value: f64) -> f64 {
        let (least, most) = self.ends;
        let stepped = match self.step > 0.0 {
            true => {
                let steps = 1.0 / self.step;
                (value * steps).round() / steps
            }
            false => value,
        };
        stepped.clamp(least, most)
    }

    fn value_at(&self, bounds: Bounds<Pixels>, x: Pixels) -> f64 {
        let is_near = |value: &f64| (x - self.x(bounds, *value)).abs() < px(PULL);
        if let Some(default) = self.default.filter(is_near) {
            return default;
        }
        let run = bounds.size.width - px(KNOB);
        let part = f64::from((x - bounds.left() - px(KNOB / 2.0)) / run).clamp(0.0, 1.0);
        let (least, most) = self.ends;
        self.limit(least + (most - least) * part)
    }

    fn key_step(&self) -> f64 {
        let (least, most) = self.ends;
        let part = (most - least) * KEY_PART;
        match self.step > 0.0 {
            true => (part / self.step).ceil() * self.step,
            false => part * 5.0,
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, value: f64, window: &mut Window) {
        let middle = bounds.center().y;
        let line = |from: Pixels, to: Pixels| {
            let (from, to) = (from.min(to), from.max(to));
            Bounds::new(point(from, middle - px(1.0)), size(to - from, px(2.0)))
        };
        let (left, right) = (self.x(bounds, self.ends.0), self.x(bounds, self.ends.1));
        let knob = self.x(bounds, value);
        let quiet = theme::faded(0xffffff, 0.18);
        window.paint_quad(fill(line(left, right), quiet).corner_radii(px(1.0)));
        let from = self.default.map_or(left, |it| self.x(bounds, it));
        window.paint_quad(fill(line(from, knob), theme::TEXT_2).corner_radii(px(1.0)));
        let is_inside = from > left + px(1.0) && from < right - px(1.0);
        if is_inside && self.default.is_some() {
            let tick = Bounds::centered_at(point(from, middle), size(px(1.0), px(8.0)));
            window.paint_quad(fill(tick, theme::CONTROL_OUTLINE));
        }
        let ball = Bounds::centered_at(point(knob, middle), size(px(KNOB), px(KNOB)));
        window.paint_quad(fill(ball, theme::TEXT).corner_radii(px(KNOB / 2.0)));
    }
}

/// The value under the pointer while the knob is held.
type Held = gpui::Entity<Option<f64>>;

fn follow(rail: Rail, value: f64, held: Held, on_change: OnChange) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let held_at = *held.read(cx);
            rail.paint(bounds, held_at.unwrap_or(value), window);
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            let (pressed, press) = (held.clone(), on_change.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                let is_here = phase == DispatchPhase::Bubble && hitbox.is_hovered(window);
                if is_here && event.button == MouseButton::Left {
                    window.prevent_default();
                    cx.stop_propagation();
                    if let Some(default) = rail.default.filter(|_| event.click_count == 2) {
                        press(Change::Set(default), window, cx);
                        return;
                    }
                    let to = rail.value_at(bounds, event.position.x);
                    pressed.update(cx, |held, _| *held = Some(to));
                    let (held, back) = (pressed.clone(), press.clone());
                    let give_up = move |window: &mut Window, cx: &mut App| {
                        held.update(cx, |held, _| *held = None);
                        back(Change::Back, window, cx);
                    };
                    hold(give_up, cx);
                    press(Change::Drag(to), window, cx);
                }
            });
            let (moved, slide) = (held.clone(), on_change.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                let last = *moved.read(cx);
                if phase != DispatchPhase::Capture || last.is_none() {
                    return;
                }
                let to = rail.value_at(bounds, event.position.x);
                if last != Some(to) {
                    moved.update(cx, |held, _| *held = Some(to));
                    slide(Change::Drag(to), window, cx);
                }
            });
            let (dropped, rest) = (held, on_change);
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if let Some(to) = dropped.update(cx, |held, _| held.take()) {
                    release_hold(cx);
                    rest(Change::Set(to), window, cx);
                }
            });
        },
    )
    .size_full()
}

impl Slider {
    /// The slider of something that can't be changed now.
    fn still(self) -> impl IntoElement {
        let (rail, value) = (self.rail, self.value);
        let sized = match self.width {
            Some(width) => div().flex_none().w(px(width)),
            None => div().flex_1().min_w(px(40.0)),
        };
        let rail = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| rail.paint(bounds, value, window),
        );
        sized
            .id(self.id)
            .role(Role::Slider)
            .aria_label(self.name)
            .aria_description("Unavailable")
            .cursor_not_allowed()
            .opacity(0.4)
            .h(px(24.0))
            .child(rail.size_full())
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.is_disabled {
            return self.still().into_any_element();
        }
        let held = window.use_keyed_state(self.id.clone(), cx, |_, _| None);
        let (rail, value, on_change) = (self.rail, self.value, self.on_change);
        let change = on_change.clone();
        let step = move |steps: f64, window: &mut Window, cx: &mut App| {
            let to = rail.limit(value + steps * rail.key_step());
            change(Change::Set(to), window, cx);
        };
        let (more, less, keys) = (step.clone(), step.clone(), step);
        let shown = self.shown.unwrap_or_default();
        let sized = match self.width {
            Some(width) => div().flex_none().w(px(width)),
            None => div().flex_1().min_w(px(40.0)),
        };
        sized
            .id(self.id)
            .role(Role::Slider)
            .aria_label(self.name)
            .aria_value(shown)
            .aria_numeric_value(value)
            .aria_min_numeric_value(rail.ends.0)
            .aria_max_numeric_value(rail.ends.1)
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                more(1.0, window, cx);
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                less(-1.0, window, cx);
            })
            .tab_index(0)
            .rounded(theme::RADIUS_CONTROL)
            .focus_visible(ring)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let steps = match event.keystroke.key.as_str() {
                    "left" | "down" => -1.0,
                    "right" | "up" => 1.0,
                    _ => return,
                };
                let by = if event.keystroke.modifiers.shift {
                    10.0
                } else {
                    1.0
                };
                cx.stop_propagation();
                keys(steps * by, window, cx);
            })
            .h(px(24.0))
            .child(follow(rail, value, held, on_change))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Bounds<Pixels> {
        Bounds::new(point(px(0.0), px(0.0)), size(px(212.0), px(24.0)))
    }

    #[test]
    fn the_knob_sticks_to_the_default_and_stays_between_the_ends() {
        let rail = Rail {
            ends: (-60.0, 12.0),
            step: 0.5,
            default: Some(0.0),
        };
        let at = rail.x(bounds(), 0.0);
        assert_eq!(rail.value_at(bounds(), at + px(3.0)), 0.0);
        assert!(rail.value_at(bounds(), at + px(6.0)) > 0.0);
        assert_eq!(rail.value_at(bounds(), px(-50.0)), -60.0);
        assert_eq!(rail.value_at(bounds(), px(500.0)), 12.0);
    }

    #[test]
    fn a_key_moves_by_whole_steps() {
        let rail = Rail {
            ends: (0.0, 400.0),
            step: 1.0,
            default: None,
        };
        assert_eq!(rail.key_step(), 4.0);
    }
}
