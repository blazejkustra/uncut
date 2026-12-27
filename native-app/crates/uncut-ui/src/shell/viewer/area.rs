//! A part of the picture for the agent to look at: a rectangle drawn on it becomes a chip, and
//! shows for as long as the chip waits in the message.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Point, Render, Role, StatefulInteractiveElement as _, Styled as _, Window, canvas, div,
    point, px, size,
};

use super::pointed::PictureArea;
use crate::agent::{Area, Chip, ChipKind};
use crate::desk::Models;
use crate::menus::add_chips;
use crate::number::clock;
use crate::parts::{Button, Look as _, words};
use crate::theme;

/// A shorter pull is a click.
const LEAST: f32 = 6.0;

#[derive(Clone, Copy)]
struct Drawn {
    from: Point<Pixels>,
    to: Point<Pixels>,
    is_done: bool,
}

pub struct AreaPick {
    models: Models,
    picture: PictureArea,
    /// Where this view starts in the window.
    origin: Rc<Cell<Point<Pixels>>>,
    focus: FocusHandle,
    drawn: Option<Drawn>,
    is_on: bool,
    pins: Vec<(Area, String)>,
}

impl AreaPick {
    pub fn new(models: Models, picture: PictureArea, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.talk, |this, talk, cx| {
            let is_on = talk.read(cx).points_at_picture;
            if this.is_on != is_on {
                this.is_on = is_on;
                this.drawn = None;
                cx.notify();
            }
            this.find_pins(cx);
        })
        .detach();
        cx.observe(&models.transport, |this, _, cx| this.find_pins(cx))
            .detach();
        Self {
            models,
            picture,
            origin: Rc::default(),
            focus: cx.focus_handle(),
            drawn: None,
            is_on: false,
            pins: Vec::new(),
        }
    }

    fn find_pins(&mut self, cx: &mut Context<Self>) {
        let frame = self.frame(cx);
        let chips = self.models.talk.read(cx).chips.iter();
        let pins: Vec<_> = chips.filter_map(|chip| pin_at(chip, frame)).collect();
        if pins != self.pins {
            self.pins = pins;
            cx.notify();
        }
    }

    fn frame(&self, cx: &App) -> f64 {
        self.models.transport.read(cx).frame().floor()
    }

    /// Points of the window for one point of the canvas.
    fn scale(&self, cx: &App) -> Option<f64> {
        let timeline = self.models.transport.read(cx).timeline()?;
        let shown = self.picture.get().filter(|area| area.w > 0.0)?;
        Some(shown.w / timeline.project().canvas.width)
    }

    fn bounds_of(&self, area: &Area, cx: &App) -> Option<Bounds<Pixels>> {
        let (shown, scale) = (self.picture.get()?, self.scale(cx)?);
        let at = |start: f64, offset: f64| px((start + offset * scale) as f32);
        Some(Bounds::new(
            point(at(shown.x, area.x), at(shown.y, area.y)) - self.origin.get(),
            size(at(0.0, area.w), at(0.0, area.h)),
        ))
    }

    /// The part of what was drawn that lies on the picture.
    fn area_of(&self, drawn: &Drawn, cx: &App) -> Option<Area> {
        let (shown, scale) = (self.picture.get()?, self.scale(cx)?);
        let across = |x: Pixels| (f64::from(x) - shown.x).clamp(0.0, shown.w);
        let down = |y: Pixels| (f64::from(y) - shown.y).clamp(0.0, shown.h);
        let (left, right) = sorted(across(drawn.from.x), across(drawn.to.x));
        let (top, bottom) = sorted(down(drawn.from.y), down(drawn.to.y));
        let least = f64::from(LEAST);
        (right - left >= least && bottom - top >= least).then(|| Area {
            x: left / scale,
            y: top / scale,
            w: (right - left) / scale,
            h: (bottom - top) / scale,
        })
    }

    fn marks(&self, cx: &App) -> Option<(f64, f64)> {
        let stage = self.models.stage.read(cx);
        let marks = stage.mark_in.zip(stage.mark_out);
        marks.filter(|(from, to)| to > from)
    }

    fn begin(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.drawn = Some(Drawn {
            from: event.position,
            to: event.position,
            is_done: false,
        });
        cx.notify();
    }

    fn draw_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some(drawn) = self.drawn.as_mut().filter(|drawn| !drawn.is_done) {
            drawn.to = event.position;
            cx.notify();
        }
    }

    fn end(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(mut drawn) = self.drawn.filter(|drawn| !drawn.is_done) else {
            return;
        };
        drawn.to = event.position;
        drawn.is_done = true;
        self.drawn = self.area_of(&drawn, cx).map(|_| drawn);
        cx.notify();
        if self.drawn.is_some() && self.marks(cx).is_none() {
            self.add((self.frame(cx), None), cx);
        }
    }

    fn add(&mut self, (from, until): (f64, Option<f64>), cx: &mut Context<Self>) {
        let area = self.drawn.and_then(|drawn| self.area_of(&drawn, cx));
        let Some(area) = area else { return };
        let models = self.models.clone();
        let fps = models.transport.read(cx).fps();
        let others = models.talk.read(cx).chips.iter();
        let others = others.filter(|chip| matches!(chip.kind, ChipKind::Area(..)));
        let chip = Chip {
            kind: ChipKind::Area(area, until),
            label: name(others.count() + 1, from / fps, until.map(|it| it / fps)),
            frame: Some(from),
            picture: None,
        };
        self.leave(cx);
        cx.defer(move |cx| add_chips(vec![chip], &models, cx));
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.drawn = None;
        let talk = self.models.talk.clone();
        cx.defer(move |cx| talk.update(cx, |talk, cx| talk.point_at_picture(false, cx)));
    }

    fn step_back(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key != "escape" {
            return;
        }
        cx.stop_propagation();
        match self.drawn.take() {
            Some(_) => cx.notify(),
            None => self.leave(cx),
        }
    }

    /// The moment, or the stretch from In to Out.
    fn choices(&self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let marks = self.marks(cx)?;
        let frame = self.frame(cx);
        let fps = self.models.transport.read(cx).fps();
        let choice = |id: &'static str, text: String, when: (f64, Option<f64>)| {
            let this = cx.entity();
            let button = match when.1 {
                Some(_) => Button::secondary(id, text),
                None => Button::primary(id, text),
            };
            button.on_press(move |_, _, cx| this.update(cx, |this, cx| this.add(when, cx)))
        };
        let at = format!("Add at {}", clock(frame / fps));
        let row = div()
            .absolute()
            .left(bounds.left())
            .top(bounds.bottom() + px(8.0))
            .flex()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(choice("area-now", at, (frame, None)))
            .child(choice(
                "area-stretch",
                "Add In to Out".to_string(),
                (marks.0, Some(marks.1)),
            ));
        Some(row.into_any_element())
    }

    fn catcher(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        let area = self.drawn.and_then(|drawn| self.area_of(&drawn, cx));
        let bounds = area.and_then(|area| self.bounds_of(&area, cx));
        let is_done = self.drawn.is_some_and(|drawn| drawn.is_done);
        let choices = bounds
            .filter(|_| is_done)
            .and_then(|bounds| self.choices(bounds, cx));
        let hint = words(
            "Draw a box around what you mean. Esc leaves.",
            theme::SMALL,
            theme::TEXT,
        );
        let hint = div()
            .absolute()
            .top(px(12.0))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(plate().child(hint));
        div()
            .id("area-pick")
            .role(Role::Group)
            .aria_label("Draw a box on the picture")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .occlude()
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.begin(event, cx)),
            )
            .on_mouse_move(cx.listener(|this, event, _, cx| this.draw_to(event, cx)))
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
            .children(choices)
            .into_any_element()
    }
}

pub(super) fn sorted(a: f64, b: f64) -> (f64, f64) {
    (a.min(b), a.max(b))
}

fn name(number: usize, from: f64, until: Option<f64>) -> String {
    let which = match number {
        1 => "Area".to_string(),
        number => format!("Area {number}"),
    };
    match until {
        Some(until) => format!("{which} {} to {}", clock(from), clock(until)),
        None => format!("{which} at {}", clock(from)),
    }
}

fn pin_at(chip: &Chip, frame: f64) -> Option<(Area, String)> {
    let ChipKind::Area(area, until) = chip.kind else {
        return None;
    };
    let from = chip.frame?;
    let shows = match until {
        Some(until) => (from..until).contains(&frame),
        None => from == frame,
    };
    shows.then(|| (area, chip.label.clone()))
}

pub(super) fn plate() -> gpui::Div {
    div()
        .px(px(8.0))
        .py(px(4.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::faded(0x000000, 0.72))
}

pub(super) fn frame_of(bounds: Bounds<Pixels>) -> gpui::Div {
    div()
        .absolute()
        .left(bounds.left())
        .top(bounds.top())
        .w(bounds.size.width)
        .h(bounds.size.height)
        .border_2()
        .border_color(theme::ACCENT)
        .bg(theme::faded(0x4a9eff, 0.08))
}

impl Render for AreaPick {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin = self.origin.clone();
        let measure = canvas(
            move |bounds, _, _| origin.set(bounds.origin),
            |_, (), _, _| (),
        );
        let pins = self.pins.iter().filter_map(|(area, label)| {
            let label = words(label.clone(), theme::SMALL, theme::TEXT);
            let label = plate().absolute().left(px(4.0)).top(px(4.0)).child(label);
            Some(frame_of(self.bounds_of(area, cx)?).child(label))
        });
        let pins: Vec<_> = pins.collect();
        let catcher = self.is_on.then(|| self.catcher(window, cx));
        div()
            .absolute()
            .inset_0()
            .type_size(theme::BODY)
            .child(measure.absolute().inset_0().size_full())
            .children(pins)
            .children(catcher)
    }
}
