use std::rc::Rc;

use gpui::{
    AccessibleAction, App, Bounds, CursorStyle, DispatchPhase, ElementId, HitboxBehavior,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point, px, size,
};

use super::{Change, hold, release_hold, ring};
use crate::number::decibels;
use crate::theme;

type OnChange = Rc<dyn Fn(Change, &mut Window, &mut App)>;

const LOUDEST: f64 = 12.0;
const SILENCE: f64 = -60.0;
/// Below this the last quarter of the way holds everything down to silence.
const KNEE: f64 = -24.0;
const CAP: (f32, f32) = (20.0, 10.0);
/// The cap stays at 0 dB this many points around it.
const PULL: f32 = 3.0;
const STEP: f64 = 0.5;

/// How far up a level is, from 0 at the bottom to 1.
pub fn level_part(db: f64) -> f32 {
    let db = db.clamp(SILENCE, LOUDEST);
    let part = match db >= KNEE {
        true => 0.25 + (db - KNEE) / (LOUDEST - KNEE) * 0.75,
        false => (db - SILENCE) / (KNEE - SILENCE) * 0.25,
    };
    part as f32
}

fn level_at(part: f32) -> f64 {
    let part = f64::from(part.clamp(0.0, 1.0));
    match part >= 0.25 {
        true => KNEE + (part - 0.25) / 0.75 * (LOUDEST - KNEE),
        false => SILENCE + part / 0.25 * (KNEE - SILENCE),
    }
}

/// Where a level is inside `bounds`. The meters beside a fader use it too.
pub fn level_y(bounds: Bounds<Pixels>, db: f64) -> Pixels {
    let run = bounds.size.height - px(CAP.1);
    bounds.bottom() - px(CAP.1 / 2.0) - run * level_part(db)
}

/// An upright slider of a volume. A drag is one change when the cap is let go.
#[derive(IntoElement)]
pub struct Fader {
    id: ElementId,
    name: SharedString,
    value: f64,
    on_change: OnChange,
}

impl Fader {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        value: f64,
        on_change: impl Fn(Change, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            value,
            on_change: Rc::new(on_change),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Held {
    /// From the pointer to the middle of the cap.
    beside: Pixels,
    value: f64,
    has_moved: bool,
}

type Hold = gpui::Entity<Option<Held>>;

fn value_at(bounds: Bounds<Pixels>, y: Pixels) -> f64 {
    if (y - level_y(bounds, 0.0)).abs() < px(PULL) {
        return 0.0;
    }
    let run = bounds.size.height - px(CAP.1);
    let up = (bounds.bottom() - px(CAP.1 / 2.0) - y) / run;
    ((level_at(up) / STEP).round() * STEP).clamp(SILENCE, LOUDEST)
}

fn cap_at(bounds: Bounds<Pixels>, value: f64) -> Bounds<Pixels> {
    let middle = point(bounds.center().x, level_y(bounds, value));
    Bounds::centered_at(middle, size(px(CAP.0), px(CAP.1)))
}

fn paint(bounds: Bounds<Pixels>, value: f64, window: &mut Window) {
    let x = bounds.center().x;
    let rail = Bounds::from_corners(
        point(x - px(1.0), level_y(bounds, LOUDEST)),
        point(x + px(1.0), level_y(bounds, SILENCE)),
    );
    window.paint_quad(fill(rail, theme::faded(0xffffff, 0.18)).corner_radii(px(1.0)));
    let zero = Bounds::centered_at(point(x, level_y(bounds, 0.0)), size(px(12.0), px(1.0)));
    window.paint_quad(fill(zero, theme::CONTROL_OUTLINE));
    let cap = cap_at(bounds, value);
    window.paint_quad(fill(cap, theme::TEXT).corner_radii(px(3.0)));
    let groove = Bounds::centered_at(cap.center(), size(px(CAP.0 - 8.0), px(1.0)));
    window.paint_quad(fill(groove, theme::DISABLED));
}

fn follow(value: f64, held: Hold, on_change: OnChange) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let now = held.read(cx).map_or(value, |held| held.value);
            paint(bounds, now, window);
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            let (pressed, press) = (held.clone(), on_change.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                let is_here = phase == DispatchPhase::Bubble && hitbox.is_hovered(window);
                if !is_here || event.button != MouseButton::Left {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                if event.click_count == 2 {
                    press(Change::Set(0.0), window, cx);
                    return;
                }
                let cap = cap_at(bounds, value);
                let beside = match cap.contains(&event.position) {
                    true => cap.center().y - event.position.y,
                    false => px(0.0),
                };
                pressed.update(cx, |it, _| {
                    *it = Some(Held {
                        beside,
                        value,
                        has_moved: false,
                    });
                });
                let (given, back) = (pressed.clone(), press.clone());
                let give_up = move |window: &mut Window, cx: &mut App| {
                    given.update(cx, |it, _| *it = None);
                    back(Change::Back, window, cx);
                };
                hold(give_up, cx);
            });
            let (moved, slide) = (held.clone(), on_change.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                let Some(last) = *moved.read(cx) else { return };
                if phase != DispatchPhase::Capture {
                    return;
                }
                let to = value_at(bounds, event.position.y + last.beside);
                if last.value != to {
                    moved.update(cx, |it, _| {
                        *it = Some(Held {
                            value: to,
                            has_moved: true,
                            ..last
                        });
                    });
                    slide(Change::Drag(to), window, cx);
                }
            });
            let (dropped, rest) = (held, on_change);
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let Some(last) = dropped.update(cx, |it, _| it.take()) else {
                    return;
                };
                release_hold(cx);
                let is_on_cap = cap_at(bounds, value).contains(&event.position);
                if last.has_moved {
                    rest(Change::Set(last.value), window, cx);
                } else if !is_on_cap {
                    rest(Change::Set(value_at(bounds, event.position.y)), window, cx);
                }
            });
        },
    )
    .size_full()
}

impl RenderOnce for Fader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let held = window.use_keyed_state(self.id.clone(), cx, |_, _| None);
        let (value, on_change) = (self.value, self.on_change);
        let change = on_change.clone();
        let step = move |by: f64, window: &mut Window, cx: &mut App| {
            let to = (value + by).clamp(SILENCE, LOUDEST);
            change(Change::Set(to), window, cx);
        };
        let (more, less) = (step.clone(), step.clone());
        div()
            .id(self.id)
            .role(Role::Slider)
            .aria_label(self.name)
            .aria_value(decibels(value))
            .aria_numeric_value(value)
            .aria_min_numeric_value(SILENCE)
            .aria_max_numeric_value(LOUDEST)
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                more(STEP, window, cx);
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                less(-STEP, window, cx);
            })
            .tab_index(0)
            .rounded(theme::RADIUS_CONTROL)
            .focus_visible(ring)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let by = match event.keystroke.key.as_str() {
                    "up" | "right" => STEP,
                    "down" | "left" => -STEP,
                    _ => return,
                };
                let times = if event.keystroke.modifiers.shift {
                    6.0
                } else {
                    1.0
                };
                cx.stop_propagation();
                step(by * times, window, cx);
            })
            .flex_none()
            .w(px(24.0))
            .h_full()
            .child(follow(value, held, on_change))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Bounds<Pixels> {
        Bounds::new(point(px(0.0), px(0.0)), size(px(24.0), px(210.0)))
    }

    #[test]
    fn half_of_the_way_is_where_volumes_are_set() {
        assert_eq!((level_part(12.0), level_part(-60.0)), (1.0, 0.0));
        assert_eq!((level_part(0.0), level_part(-24.0)), (0.75, 0.25));
        for db in [-50.0, -24.0, -6.0, 3.5] {
            assert!((level_at(level_part(db)) - db).abs() < 1e-4);
        }
    }

    #[test]
    fn the_cap_sticks_to_nothing_and_stays_on_the_rail() {
        let zero = level_y(bounds(), 0.0);
        assert_eq!(value_at(bounds(), zero + px(2.0)), 0.0);
        assert!(value_at(bounds(), zero + px(6.0)) < 0.0);
        assert_eq!(value_at(bounds(), px(-40.0)), LOUDEST);
        assert_eq!(value_at(bounds(), px(400.0)), SILENCE);
    }
}
