//! One word asked for beside the pointer: a name or a speed.

use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Pixels, Point, Render, SharedString, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use crate::parts::{Popups, TextField};

type Done = Rc<dyn Fn(&str, &mut Window, &mut App)>;

struct Field {
    label: SharedString,
    input: Entity<InputState>,
    /// Only another word is taken. None: whatever it is, once Enter says so.
    before: Option<String>,
    is_entered: bool,
    done: Option<Done>,
}

/// Enter and a press elsewhere take what was typed, Esc leaves things as they are.
pub fn ask(
    label: &'static str,
    now: String,
    at: Point<Pixels>,
    done: impl Fn(&str, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let input = cx.new(|cx| InputState::new(window, cx).default_value(now.clone()));
    show(label, &input, Some(now), at, Rc::new(done), window, cx);
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        input.select_all(window, cx);
    });
}

/// For something that isn't there yet. Enter makes it, with the usual name when none is typed.
pub fn ask_new(
    label: &'static str,
    usual: &'static str,
    at: Point<Pixels>,
    done: impl Fn(&str, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(usual));
    show(label, &input, None, at, Rc::new(done), window, cx);
    input.update(cx, |input, cx| input.focus(window, cx));
}

fn show(
    label: &'static str,
    input: &Entity<InputState>,
    before: Option<String>,
    at: Point<Pixels>,
    done: Done,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| Field::new(label, input.clone(), before, done, window, cx));
    Popups::panel_at(at, view.into(), window, cx);
}

impl Field {
    fn new(
        label: &'static str,
        input: Entity<InputState>,
        before: Option<String>,
        done: Done,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.is_entered = true;
                window.defer(cx, Popups::close_panel_of);
            }
        })
        .detach();
        cx.on_release_in(window, Self::finish).detach();
        Self {
            label: label.into(),
            input,
            before,
            is_entered: false,
            done: Some(done),
        }
    }

    fn give_up(&mut self, event: &KeyDownEvent, _: &mut Window, _: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.done = None;
        }
    }

    fn finish(&mut self, window: &mut Window, cx: &mut App) {
        let text = self.input.read(cx).value().trim().to_string();
        let is_taken = match &self.before {
            Some(before) => text != *before,
            None => self.is_entered,
        };
        if let Some(done) = self.done.take().filter(|_| is_taken) {
            done(&text, window, cx);
        }
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .capture_key_down(cx.listener(Self::give_up))
            .p(px(8.0))
            .w(px(240.0))
            .child(TextField::new(self.label.clone(), &self.input))
    }
}
