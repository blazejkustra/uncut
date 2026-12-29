//! Where the playhead of the viewer is, as a time that can be typed.

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use crate::number::{leading_zeros, timecode_text, typed_moment};
use crate::parts::{Look as _, Popups, TextField, Toast, go_home, ring};
use crate::theme;
use crate::transport::Transport;

const TIMES: &str = "Type a time such as 0:12, 3.5 s, 30 f or 00:00:12:06, which ends in frames.";

pub struct TimeField {
    transport: Entity<Transport>,
    typing: Option<Entity<InputState>>,
}

impl TimeField {
    pub fn new(transport: Entity<Transport>, cx: &mut Context<Self>) -> Self {
        cx.observe(&transport, |_, _, cx| cx.notify()).detach();
        Self {
            transport,
            typing: None,
        }
    }

    fn time(&self, cx: &Context<Self>) -> String {
        let transport = self.transport.read(cx);
        let frame = match transport.source() {
            Some(_) => transport.source_frame(),
            None => transport.frame(),
        };
        timecode_text(frame, transport.fps())
    }

    fn go_to(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(frame) = typed_moment(text, self.transport.read(cx).fps()) else {
            Popups::toast(Toast::new(TIMES), window, cx);
            return;
        };
        self.transport
            .update(cx, |transport, cx| match transport.source() {
                Some(_) => transport.seek_source(frame, false, cx),
                None => transport.seek(frame, cx),
            });
    }

    fn type_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.time(cx);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(now));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            let goes = matches!(event, InputEvent::PressEnter { .. });
            if !(goes || matches!(event, InputEvent::Blur)) || this.typing.take().is_none() {
                return;
            }
            cx.notify();
            if goes {
                go_home(window, cx);
                let text = input.read(cx).value();
                this.go_to(&text, window, cx);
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

    fn field(input: &Entity<InputState>, cx: &mut Context<Self>) -> AnyElement {
        div()
            .w(px(108.0))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.typing = None;
                    go_home(window, cx);
                    cx.notify();
                }
            }))
            .child(TextField::new("Time", input))
            .into_any_element()
    }
}

impl Render for TimeField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(input) = self.typing.clone() {
            return Self::field(&input, cx);
        }
        let time = self.time(cx);
        let (quiet, loud) = time.split_at(leading_zeros(&time));
        div()
            .id("time")
            .role(Role::Button)
            .aria_label("Time")
            .aria_value(time.clone())
            .tab_index(0)
            .flex()
            .px(px(4.0))
            .mx(px(-4.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_text()
            .focus_visible(ring)
            .hover(|style| style.bg(theme::HOVER))
            .type_size(theme::BODY)
            .figures()
            .on_click(cx.listener(|this, _, window, cx| this.type_time(window, cx)))
            .child(div().text_color(theme::DISABLED).child(quiet.to_string()))
            .child(div().text_color(theme::TEXT).child(loud.to_string()))
            .into_any_element()
    }
}
