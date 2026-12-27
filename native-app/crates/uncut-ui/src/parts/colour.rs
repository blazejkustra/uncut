//! A colour: its swatch, and the picker it opens.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, CursorStyle, DispatchPhase, ElementId,
    Entity, HitboxBehavior, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    RenderOnce, Rgba, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, fill, linear_color_stop, linear_gradient, point, px, size,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::text_field::bare_input;
use super::{Look as _, Popups, Press, Tip, hold, release_hold, ring, words};
use crate::kits::offer;
use crate::theme;

/// What a picker does to a colour, as the project writes it.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// While it is dragged. Nothing is kept yet.
    Drag(String),
    Set(String),
    /// The drag was given up.
    Back,
}

type OnPaint = Rc<dyn Fn(Paint, &mut Window, &mut App)>;

/// A colour with a name of its own, such as those of the project's theme.
#[derive(Clone)]
pub struct Named {
    pub name: SharedString,
    /// What the project keeps.
    pub value: String,
    pub colour: Rgba,
}

pub fn parse_hex(text: &str) -> Option<Rgba> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.is_ascii() {
        return None;
    }
    let long: String = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        6 | 8 => digits[..6].to_string(),
        _ => return None,
    };
    u32::from_str_radix(&long, 16)
        .ok()
        .map(|rgb| theme::faded(rgb, 1.0))
}

pub fn hex_of(colour: Rgba) -> String {
    let byte = |part: f32| (part * 255.0).round() as u8;
    let (r, g, b) = (byte(colour.r), byte(colour.g), byte(colour.b));
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Hue from 0 to 1, saturation and brightness.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv {
    h: f32,
    s: f32,
    v: f32,
}

impl Hsv {
    fn of(colour: Rgba) -> Self {
        let (r, g, b) = (colour.r, colour.g, colour.b);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let spread = most - least;
        let sixth = match spread {
            0.0 => 0.0,
            _ if most == r => ((g - b) / spread).rem_euclid(6.0),
            _ if most == g => (b - r) / spread + 2.0,
            _ => (r - g) / spread + 4.0,
        };
        Self {
            h: sixth / 6.0,
            s: if most == 0.0 { 0.0 } else { spread / most },
            v: most,
        }
    }

    fn colour(self) -> Rgba {
        let channel = |shift: f32| {
            let k = (shift + self.h * 6.0).rem_euclid(6.0);
            self.v - self.v * self.s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Rgba {
            r: channel(5.0),
            g: channel(3.0),
            b: channel(1.0),
            a: 1.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Field,
    Hue,
}

pub struct Picker {
    now: Hsv,
    /// Where a drag began.
    before: Hsv,
    chosen: String,
    held: Option<Part>,
    named: Vec<Named>,
    hex: Entity<InputState>,
    on_paint: OnPaint,
}

const WIDTH: f32 = 208.0;

impl Picker {
    fn new(
        chosen: Named,
        named: Vec<Named>,
        on_paint: OnPaint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let written = hex_of(chosen.colour);
        let hex = cx.new(|cx| InputState::new(window, cx).default_value(written));
        cx.subscribe_in(&hex, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some(colour) = parse_hex(&input.read(cx).value())
            {
                this.now = Hsv::of(colour);
                this.set(hex_of(colour), window, cx);
            }
        })
        .detach();
        Self {
            now: Hsv::of(chosen.colour),
            before: Hsv::of(chosen.colour),
            chosen: chosen.value,
            held: None,
            named,
            hex,
            on_paint,
        }
    }

    fn write_hex(&self, window: &mut Window, cx: &mut Context<Self>) {
        let written = hex_of(self.now.colour());
        self.hex
            .update(cx, |input, cx| input.set_value(written, window, cx));
    }

    fn set(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = value.clone();
        (self.on_paint)(Paint::Set(value), window, cx);
        self.write_hex(window, cx);
        cx.notify();
    }

    fn move_to(&mut self, part: Part, x: f32, y: f32) {
        match part {
            Part::Field => (self.now.s, self.now.v) = (x, 1.0 - y),
            Part::Hue => self.now.h = x.min(0.9999),
        }
    }

    fn drag(&mut self, part: Part, at: (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        if self.held.replace(part).is_none() {
            self.before = self.now;
            let view = cx.weak_entity();
            let give_up = move |window: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| this.give_up(window, cx)).ok();
            };
            hold(give_up, cx);
        }
        self.move_to(part, at.0, at.1);
        (self.on_paint)(Paint::Drag(hex_of(self.now.colour())), window, cx);
        self.write_hex(window, cx);
        cx.notify();
    }

    fn drop_knob(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            release_hold(cx);
            let value = hex_of(self.now.colour());
            self.set(value, window, cx);
        }
    }

    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.held = None;
        self.now = self.before;
        (self.on_paint)(Paint::Back, window, cx);
        self.write_hex(window, cx);
        cx.notify();
    }

    fn step(
        &mut self,
        part: Part,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by = if event.keystroke.modifiers.shift {
            0.1
        } else {
            0.01
        };
        let (x, y) = match event.keystroke.key.as_str() {
            "left" => (-by, 0.0),
            "right" => (by, 0.0),
            "up" => (0.0, -by),
            "down" => (0.0, by),
            _ => return,
        };
        cx.stop_propagation();
        let (from_x, from_y) = match part {
            Part::Field => (self.now.s, 1.0 - self.now.v),
            Part::Hue => (self.now.h, 0.0),
        };
        self.move_to(
            part,
            (from_x + x).clamp(0.0, 1.0),
            (from_y + y).clamp(0.0, 1.0),
        );
        let value = hex_of(self.now.colour());
        self.set(value, window, cx);
    }

    fn area(&self, part: Part, height: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (now, view) = (self.now, cx.entity());
        let is_held = self.held == Some(part);
        let name = match part {
            Part::Field => "Saturation and brightness",
            Part::Hue => "Hue",
        };
        let area = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                match part {
                    Part::Field => paint_field(bounds, now, window),
                    Part::Hue => paint_hues(bounds, now, window),
                }
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                let pressed = view.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let is_here = phase == DispatchPhase::Bubble && hitbox.is_hovered(window);
                    if is_here && event.button == MouseButton::Left {
                        window.prevent_default();
                        cx.stop_propagation();
                        let at = share(bounds, event.position);
                        pressed.update(cx, |this, cx| this.drag(part, at, window, cx));
                    }
                });
                if !is_held {
                    return;
                }
                let moved = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture() {
                        let at = share(bounds, event.position);
                        moved.update(cx, |this, cx| this.drag(part, at, window, cx));
                    }
                });
                let dropped = view;
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() {
                        dropped.update(cx, |this, cx| this.drop_knob(window, cx));
                    }
                });
            },
        );
        div()
            .id(name)
            .role(Role::Slider)
            .aria_label(name)
            .aria_value(hex_of(now.colour()))
            .tab_index(0)
            .h(px(height))
            .rounded(theme::RADIUS_CONTROL)
            .focus_visible(ring)
            .on_key_down(cx.listener(move |this, event, window, cx| {
                this.step(part, event, window, cx);
            }))
            .child(area.size_full())
    }

    fn swatches(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let named = self.named.iter().map(|it| {
            let (value, colour) = (it.value.clone(), it.colour);
            let is_chosen = self.chosen == it.value;
            swatch(
                SharedString::from(it.value.clone()),
                it.name.clone(),
                colour,
                is_chosen,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.now = Hsv::of(colour);
                this.set(value.clone(), window, cx);
            }))
        });
        div().flex().flex_wrap().gap(px(6.0)).children(named)
    }
}

fn share(bounds: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
    let x = (at.x - bounds.left()) / bounds.size.width;
    let y = (at.y - bounds.top()) / bounds.size.height;
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
}

fn blend(angle: f32, from: Rgba, to: Rgba) -> gpui::Background {
    linear_gradient(
        angle,
        linear_color_stop(from, 0.0),
        linear_color_stop(to, 1.0),
    )
}

fn paint_knob(at: Point<Pixels>, colour: Rgba, window: &mut Window) {
    let ball = |across: f32, colour: Rgba| {
        let bounds = Bounds::centered_at(at, size(px(across), px(across)));
        fill(bounds, colour).corner_radii(px(across / 2.0))
    };
    window.paint_quad(ball(14.0, theme::faded(0x000000, 0.4)));
    window.paint_quad(ball(12.0, theme::WHITE));
    window.paint_quad(ball(8.0, colour));
}

fn paint_field(bounds: Bounds<Pixels>, now: Hsv, window: &mut Window) {
    let full = Hsv {
        s: 1.0,
        v: 1.0,
        ..now
    };
    let round = px(6.0);
    window.paint_quad(fill(bounds, full.colour()).corner_radii(round));
    let white = blend(90.0, theme::WHITE, theme::faded(0xffffff, 0.0));
    window.paint_quad(fill(bounds, white).corner_radii(round));
    let black = blend(
        180.0,
        theme::faded(0x000000, 0.0),
        theme::faded(0x000000, 1.0),
    );
    window.paint_quad(fill(bounds, black).corner_radii(round));
    let at = bounds.origin
        + point(
            bounds.size.width * now.s,
            bounds.size.height * (1.0 - now.v),
        );
    paint_knob(at, now.colour(), window);
}

fn paint_hues(bounds: Bounds<Pixels>, now: Hsv, window: &mut Window) {
    let strip = Bounds::new(
        point(bounds.left(), bounds.center().y - px(4.0)),
        size(bounds.size.width, px(8.0)),
    );
    let part = strip.size.width / 6.0;
    let hue = |sixth: usize| Hsv {
        h: sixth as f32 / 6.0,
        s: 1.0,
        v: 1.0,
    };
    for sixth in 0..6 {
        let place = Bounds::new(
            strip.origin + point(part * sixth as f32, px(0.0)),
            size(part + px(0.5), strip.size.height),
        );
        let colours = blend(90.0, hue(sixth).colour(), hue(sixth + 1).colour());
        window.paint_quad(fill(place, colours));
    }
    let at = point(strip.left() + strip.size.width * now.h, strip.center().y);
    paint_knob(
        at,
        Hsv {
            s: 1.0,
            v: 1.0,
            ..now
        }
        .colour(),
        window,
    );
}

fn swatch(
    id: impl Into<ElementId>,
    name: SharedString,
    colour: Rgba,
    is_chosen: bool,
) -> gpui::Stateful<gpui::Div> {
    let border = if is_chosen {
        theme::TEXT
    } else {
        theme::BORDER_STRONG
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .aria_selected(is_chosen)
        .tab_index(0)
        .size(px(20.0))
        .rounded(px(5.0))
        .bg(colour)
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .focus_visible(ring)
        .tooltip(Tip::view(name, SharedString::default(), None))
        .tooltip_show_delay(theme::TOOLTIP_AFTER)
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hex = div()
            .flex()
            .items_center()
            .justify_between()
            .child(words("Hex", theme::SMALL, theme::TEXT_2))
            .child(
                div()
                    .w(px(88.0))
                    .h(px(theme::DENSE))
                    .rounded(theme::RADIUS_CONTROL)
                    .bg(theme::RAISED)
                    .type_size(theme::SMALL)
                    .child(
                        bare_input("Hex".into(), &self.hex, theme::SMALL)
                            .h(px(24.0))
                            .px(px(6.0)),
                    ),
            );
        div()
            .id("colour-picker")
            .role(Role::Group)
            .aria_label("Colour")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w(px(WIDTH + 24.0))
            .p(px(12.0))
            .child(self.area(Part::Field, 132.0, cx))
            .child(self.area(Part::Hue, 16.0, cx))
            .child(hex)
            .child(self.swatches(cx))
    }
}

/// A swatch with the colour's name or number beside it.
#[derive(IntoElement)]
pub struct ColourField {
    id: ElementId,
    name: SharedString,
    now: Named,
    named: Vec<Named>,
    disabled: Option<SharedString>,
    on_paint: OnPaint,
}

impl ColourField {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        now: Named,
        named: Vec<Named>,
        on_paint: impl Fn(Paint, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            now,
            named,
            disabled: None,
            on_paint: Rc::new(on_paint),
        }
    }

    /// The reason it can't be used, if it can't.
    pub fn disabled(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.disabled = reason.map(Into::into);
        self
    }
}

impl RenderOnce for ColourField {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let place = Rc::new(std::cell::Cell::new(Bounds::default()));
        let placed = place.clone();
        let measure = canvas(move |bounds, _, _| placed.set(bounds), |_, _, _, _| ());
        let shown = self.now.name.clone();
        let (now, named, paint) = (self.now.clone(), self.named, self.on_paint);
        let open = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            let mut all = offer(window, cx).colours;
            all.extend(named.iter().cloned());
            let (now, paint) = (now.clone(), paint.clone());
            let picker = cx.new(|cx| Picker::new(now, all, paint, window, cx));
            let bounds = place.get();
            Popups::panel_under(&Press { bounds }, picker.into(), window, cx);
        };
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(format!("{}, {shown}", self.name))
            .tab_index(0)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .h(px(theme::DENSE))
            .pl(px(4.0))
            .pr(px(8.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .focus_visible(ring)
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .map(|it| match self.disabled {
                Some(reason) => it
                    .cursor_not_allowed()
                    .opacity(0.5)
                    .aria_description(format!("Unavailable. {reason}")),
                None => it
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::HOVER))
                    .on_click(open),
            })
            .child(measure.absolute().inset_0())
            .child(
                div()
                    .size(px(16.0))
                    .rounded(px(4.0))
                    .bg(self.now.colour)
                    .border_1()
                    .border_color(theme::BORDER_STRONG),
            )
            .child(
                words(shown, theme::SMALL, theme::TEXT)
                    .font_weight(theme::MEDIUM)
                    .figures(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_read_long_and_short() {
        assert_eq!(parse_hex("#f80").map(hex_of).as_deref(), Some("#FF8800"));
        assert_eq!(parse_hex("4a9eff").map(hex_of).as_deref(), Some("#4A9EFF"));
        assert_eq!(parse_hex("blue"), None);
    }

    #[test]
    fn colours_survive_the_way_through_hue_and_back() {
        for text in [
            "#000000", "#FFFFFF", "#F5C26B", "#0B1D3A", "#4A9EFF", "#FF0055",
        ] {
            let colour = parse_hex(text).unwrap();
            assert_eq!(hex_of(Hsv::of(colour).colour()), text);
        }
    }
}
