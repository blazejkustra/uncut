use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AccessibleAction, AnyElement, App, AppContext as _, Context, ElementId, Entity,
    InteractiveElement as _, IntoElement, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::text_field::bare_input;
use super::{Look as _, Popups, Toast, go_home, hold, release_hold, ring};
use crate::number::typed;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// While it is dragged. Nothing is kept yet.
    Drag(f64),
    Set(f64),
    /// The drag was given up.
    Back,
}

#[derive(Clone, Copy, PartialEq)]
enum Label {
    None,
    Before,
    Inside,
    /// Of a row this wide, and dragged like the number.
    Leading(f32),
}

type OnChange = Rc<dyn Fn(Change, &mut Window, &mut App)>;
type Read = Rc<dyn Fn(&str) -> Option<f64>>;

/// What a toast is about that says why a typed value wasn't taken.
const UNREADABLE: &str = "a typed number";

/// Points of a drag for one step.
const DRAG_STEP: f32 = 2.0;

/// A number with its unit: drag it, click to type, or step with the arrow keys.
#[derive(IntoElement)]
pub struct NumberField {
    id: ElementId,
    name: SharedString,
    words: SharedString,
    value: f64,
    shown: SharedString,
    is_mixed: bool,
    step: f64,
    range: (f64, f64),
    default: Option<f64>,
    read: Option<Read>,
    hint: &'static str,
    label: Label,
    between: Option<AnyElement>,
    width: Option<f32>,
    fills: bool,
    disabled: Option<SharedString>,
    on_change: OnChange,
}

impl NumberField {
    /// `shown` is the value as written with its unit.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        value: f64,
        shown: impl Into<SharedString>,
        on_change: impl Fn(Change, &mut Window, &mut App) + 'static,
    ) -> Self {
        let name = name.into();
        Self {
            id: id.into(),
            words: name.clone(),
            name,
            value,
            shown: shown.into(),
            is_mixed: false,
            step: 1.0,
            range: (f64::MIN, f64::MAX),
            default: None,
            read: None,
            hint: "Type a number.",
            label: Label::Before,
            between: None,
            width: None,
            fills: false,
            disabled: None,
            on_change: Rc::new(on_change),
        }
    }

    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    pub fn range(mut self, least: f64, most: f64) -> Self {
        self.range = (least, most);
        self
    }

    pub fn default_value(mut self, value: f64) -> Self {
        self.default = Some(value);
        self
    }

    /// Reads what was typed, when it is more than a number. The hint says what it takes.
    pub fn read(
        mut self,
        hint: &'static str,
        read: impl Fn(&str) -> Option<f64> + 'static,
    ) -> Self {
        self.read = Some(Rc::new(read));
        self.hint = hint;
        self
    }

    /// What stands beside it, when its name is longer.
    pub fn label(mut self, words: impl Into<SharedString>) -> Self {
        self.words = words.into();
        self
    }

    /// Several items have different values.
    pub fn mixed(mut self, is_mixed: bool) -> Self {
        self.is_mixed = is_mixed;
        self
    }

    pub fn without_label(mut self) -> Self {
        self.label = Label::None;
        self
    }

    /// Its name takes this much of the row before it, and something else stands between them.
    pub fn leading_label(mut self, width: f32, between: impl IntoElement) -> Self {
        self.label = Label::Leading(width);
        self.between = Some(between.into_any_element());
        self
    }

    pub fn label_inside(mut self) -> Self {
        self.label = Label::Inside;
        self
    }

    /// As wide as the space it has.
    pub fn filling(mut self) -> Self {
        self.fills = true;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn disabled(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.disabled = reason.map(Into::into);
        self
    }
}

#[derive(Default)]
struct Field {
    drag: Option<Held>,
    typing: Option<Entity<InputState>>,
}

#[derive(Clone, Copy)]
struct Held {
    x: Pixels,
    value: f64,
    last: Option<f64>,
    /// A press on the number that goes nowhere starts typing.
    types: bool,
}

#[derive(Clone)]
struct Rules {
    shown: SharedString,
    value: f64,
    is_mixed: bool,
    step: f64,
    range: (f64, f64),
    read: Option<Read>,
    hint: &'static str,
    on_change: OnChange,
}

impl Rules {
    fn limit(&self, value: f64) -> f64 {
        let steps = 1.0 / (self.step * 0.1);
        ((value * steps).round() / steps).clamp(self.range.0, self.range.1)
    }

    fn stepped(&self, steps: f64, modifiers: &Modifiers) -> f64 {
        let scale = match (modifiers.shift, modifiers.alt) {
            (true, _) => 10.0,
            (_, true) => 0.1,
            _ => 1.0,
        };
        self.limit(self.value + steps * self.step * scale)
    }

    fn send(&self, change: Change, window: &mut Window, cx: &mut App) {
        (self.on_change)(change, window, cx);
    }

    fn parse(&self, text: &str) -> Option<f64> {
        match &self.read {
            Some(read) => read(text),
            None => typed(text, self.value),
        }
        .map(|value| self.limit(value))
    }

    fn take(&self, text: &str, window: &mut Window, cx: &mut App) {
        if text.trim().is_empty() || text == self.shown.as_ref() {
            return;
        }
        match self.parse(text) {
            Some(value) => {
                window.defer(cx, |window, cx| Popups::settle(UNREADABLE, window, cx));
                if self.is_mixed || value != self.value {
                    self.send(Change::Set(value), window, cx);
                }
            }
            None => {
                let toast = Toast::new(format!("Can't read \"{}\". {}", text.trim(), self.hint))
                    .about(UNREADABLE);
                window.defer(cx, move |window, cx| {
                    Popups::toast(toast, window, cx);
                });
            }
        }
    }
}

impl Field {
    fn type_in(&mut self, rules: Rules, window: &mut Window, cx: &mut Context<Self>) {
        let shown = rules.shown.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
        cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
            let is_done = matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur);
            if !is_done || this.typing.is_none() {
                return;
            }
            this.typing = None;
            cx.notify();
            let typed = input.read(cx).value();
            rules.take(&typed, window, cx);
            if matches!(event, InputEvent::PressEnter { .. }) {
                go_home(window, cx);
            }
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.typing = Some(input);
        cx.notify();
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, rules: &Rules) -> Option<f64> {
        let held = self.drag.as_mut()?;
        let steps = (f32::from(event.position.x - held.x) / DRAG_STEP).trunc();
        if steps == 0.0 && held.last.is_none() {
            return None;
        }
        let from = Rules {
            value: held.value,
            ..rules.clone()
        };
        let value = from.stepped(f64::from(steps), &event.modifiers);
        (held.last != Some(value)).then(|| {
            held.last = Some(value);
            value
        })
    }
}

impl RenderOnce for NumberField {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let field = window.use_keyed_state(self.id.clone(), cx, |_, _| Field::default());
        let rules = Rules {
            shown: self.shown.clone(),
            value: self.value,
            is_mixed: self.is_mixed,
            step: self.step,
            range: self.range,
            read: self.read.clone(),
            hint: self.hint,
            on_change: self.on_change.clone(),
        };
        let typing = field.read(cx).typing.clone();
        let is_dragged = field.read(cx).drag.is_some();
        let fills = self.fills;
        let label = (self.label == Label::Before).then(|| {
            let (rules, default) = (rules.clone(), self.default);
            div()
                .id("label")
                .type_size(theme::SMALL)
                .text_color(theme::TEXT_3)
                .child(self.words.clone())
                .on_click(move |event, window, cx| {
                    if let Some(default) = default.filter(|_| event.click_count() == 2) {
                        rules.send(Change::Set(default), window, cx);
                    }
                })
        });
        let leading = match self.label {
            Label::Leading(width) => {
                let (rules, default) = (rules.clone(), self.default);
                let (held, is_enabled) = (field.clone(), self.disabled.is_none());
                let name = div()
                    .id("leading-label")
                    .flex_none()
                    .w(px(width))
                    .truncate()
                    .type_size(theme::SMALL)
                    .text_color(theme::TEXT_2)
                    .child(self.words.clone());
                Some(name.when(is_enabled, |it| {
                    it.cursor_ew_resize().on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, window, cx| match default {
                            Some(default) if event.click_count == 2 => {
                                rules.send(Change::Set(default), window, cx);
                            }
                            _ => take_hold(&held, &rules, event, false, window, cx),
                        },
                    )
                }))
            }
            _ => None,
        };
        let is_row = leading.is_some();
        let between = self.between.take();
        let between = between.map(|it| div().flex().flex_1().justify_end().child(it));
        let value = match typing {
            Some(input) => typed_box(self.name.clone(), &input, field).into_any_element(),
            None => self.value_box(rules, field, is_dragged).into_any_element(),
        };
        let around = match fills || is_row {
            true => div().flex_1().min_w_0(),
            false => div().flex_none(),
        };
        around
            .flex()
            .items_center()
            .gap(px(if is_row { 8.0 } else { 6.0 }))
            .children(label)
            .children(leading)
            .children(between)
            .child(value)
    }
}

fn typed_box(
    name: SharedString,
    input: &Entity<InputState>,
    field: Entity<Field>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .h(px(theme::DENSE))
        .min_w(px(46.0))
        .max_w(px(96.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::ACTIVE)
        .border_1()
        .border_color(theme::ACCENT)
        .type_size(theme::SMALL)
        .font_weight(theme::MEDIUM)
        .figures()
        .on_key_down(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                field.update(cx, |field, cx| {
                    field.typing = None;
                    cx.notify();
                });
                go_home(window, cx);
            }
        })
        .child(bare_input(name, input, theme::SMALL).px(px(5.0)))
}

impl NumberField {
    fn value_box(self, rules: Rules, field: Entity<Field>, is_dragged: bool) -> impl IntoElement {
        let enabled = self.disabled.is_none();
        let watch = is_dragged.then(|| follow_drag(rules.clone(), field.clone()));
        let (more, less, keys) = (rules.clone(), rules.clone(), rules.clone());
        let (pressed, typed) = (field.clone(), field);
        let pressing = rules;
        let label = (self.label == Label::Inside).then(|| {
            div()
                .flex_1()
                .font_weight(theme::REGULAR)
                .text_color(theme::TEXT_3)
                .child(self.words.clone())
        });
        div()
            .id(self.id)
            .role(Role::SpinButton)
            .aria_label(self.name)
            .aria_value(self.shown.clone())
            .aria_numeric_value(self.value)
            .when_some(self.disabled, |it, reason| {
                it.aria_description(format!("Unavailable. {reason}"))
            })
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                more.send(
                    Change::Set(more.stepped(1.0, &Modifiers::none())),
                    window,
                    cx,
                );
            })
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                less.send(
                    Change::Set(less.stepped(-1.0, &Modifiers::none())),
                    window,
                    cx,
                );
            })
            .tab_index(0)
            .flex()
            .items_center()
            .justify_end()
            .h(px(22.0))
            .px(px(6.0))
            .when_some(self.width, |it, width| it.w(px(width)))
            .when(self.fills, |it| it.flex_1().min_w_0())
            .rounded(px(5.0))
            .bg(if is_dragged {
                theme::ACTIVE
            } else {
                theme::RAISED
            })
            .type_size(theme::SMALL)
            .font_weight(theme::MEDIUM)
            .figures()
            .whitespace_nowrap()
            .text_color(if enabled {
                theme::TEXT
            } else {
                theme::DISABLED
            })
            .focus_visible(ring)
            .when(!enabled, |it| it.cursor_not_allowed())
            .when(enabled, |it| {
                it.cursor_ew_resize()
                    .hover(|style| style.bg(theme::HOVER))
                    .on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, window, cx| {
                            take_hold(&pressed, &pressing, event, true, window, cx);
                        },
                    )
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        let steps = match event.keystroke.key.as_str() {
                            "up" => 1.0,
                            "down" => -1.0,
                            "enter" => {
                                cx.stop_propagation();
                                typed.update(cx, |field, cx| {
                                    field.type_in(keys.clone(), window, cx);
                                });
                                return;
                            }
                            _ => return,
                        };
                        cx.stop_propagation();
                        let value = keys.stepped(steps, &event.keystroke.modifiers);
                        keys.send(Change::Set(value), window, cx);
                    })
            })
            .children(label)
            .child(self.shown)
            .children(watch)
    }
}

fn take_hold(
    field: &Entity<Field>,
    rules: &Rules,
    event: &MouseDownEvent,
    types: bool,
    window: &mut Window,
    cx: &mut App,
) {
    window.prevent_default();
    cx.stop_propagation();
    let (held, back) = (field.clone(), rules.clone());
    let give_up = move |window: &mut Window, cx: &mut App| {
        held.update(cx, |field, cx| {
            field.drag = None;
            cx.notify();
        });
        back.send(Change::Back, window, cx);
    };
    hold(give_up, cx);
    field.update(cx, |field, cx| {
        field.drag = Some(Held {
            x: event.position.x,
            value: rules.value,
            last: None,
            types,
        });
        cx.notify();
    });
}

/// Follows the pointer everywhere while the value is held.
fn follow_drag(rules: Rules, field: Entity<Field>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let (dragged, moving) = (field.clone(), rules.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    let value = dragged.update(cx, |field, _| field.drag_to(event, &moving));
                    if let Some(value) = value {
                        moving.send(Change::Drag(value), window, cx);
                    }
                }
            });
            let (dropped, ending) = (field, rules);
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                let held = match phase.capture() {
                    true => dropped.update(cx, |field, cx| {
                        cx.notify();
                        field.drag.take()
                    }),
                    false => return,
                };
                if held.is_some() {
                    release_hold(cx);
                }
                match held {
                    Some(Held {
                        last: Some(value), ..
                    }) => {
                        ending.send(Change::Set(value), window, cx);
                    }
                    Some(Held { types: true, .. }) => dropped.update(cx, |field, cx| {
                        field.type_in(ending.clone(), window, cx);
                    }),
                    _ => {}
                }
            });
        },
    )
    .absolute()
}
