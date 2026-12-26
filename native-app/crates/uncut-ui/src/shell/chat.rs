//! The chat's column. The agent isn't in this build: its place, its header and its composer are.

use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{Textarea, TextareaState};

use crate::assets::Icon;
use crate::commands::LATER;
use crate::parts::{Button, Look as _, words};
use crate::theme;

pub struct Chat {
    draft: Entity<TextareaState>,
}

impl Chat {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .placeholder("Ask for an edit")
        });
        Self { draft }
    }

    fn header(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(40.0))
            .pl(px(17.0))
            .pr(px(8.0))
            .child(div().size(px(7.0)).rounded_full().bg(theme::DISABLED))
            .child(
                Button::quiet("agent", "Editor")
                    .named("Agents")
                    .chevron()
                    .disabled(Some(LATER)),
            )
            .child(div().flex_1())
            .child(
                Button::quiet("plan", "Plan")
                    .size(theme::SMALL)
                    .disabled(Some(LATER)),
            )
            .child(Button::icon("new-chat", Icon::Compose, "New chat").disabled(Some(LATER)))
            .child(Button::icon("chat-more", Icon::More, "More").disabled(Some(LATER)))
    }

    fn empty(&self) -> impl IntoElement {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .px(px(32.0))
            .text_center()
            .child(
                words("No agent in this build yet", theme::BODY, theme::TEXT_2)
                    .font_weight(theme::MEDIUM),
            )
            .child(
                words(
                    "Everything else works by hand.",
                    theme::SMALL,
                    theme::TEXT_3,
                )
                .whitespace_normal(),
            )
    }
}

/// The field with its row of buttons, as in the chat and on Welcome.
pub fn composer(
    name: &'static str,
    draft: &Entity<TextareaState>,
    lines: f32,
    left: Vec<gpui::AnyElement>,
    right: Vec<gpui::AnyElement>,
) -> impl IntoElement {
    let field = Textarea::new(draft)
        .appearance(false)
        .bordered(false)
        .aria_label(name);
    let row =
        |items: Vec<gpui::AnyElement>| div().flex().items_center().gap(px(4.0)).children(items);
    div()
        .id("composer")
        .role(Role::Group)
        .aria_label("Composer")
        .flex()
        .flex_col()
        .rounded(theme::RADIUS_SHEET)
        .bg(theme::RAISED)
        .border_1()
        .border_color(theme::BORDER_STRONG)
        .p(px(8.0))
        .gap(px(6.0))
        .type_size(theme::CHAT)
        .child(div().min_h(px(lines)).pt(px(4.0)).child(field))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(row(left))
                .child(row(right)),
        )
}

pub fn send_button() -> Button {
    Button::icon("send", Icon::Send, "Send")
        .height(28.0)
        .round()
        .disabled(Some(LATER))
        .filled()
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let add = Button::icon("attach", Icon::Plus, "Add to the message").disabled(Some(LATER));
        let field = composer(
            "Message to the agent",
            &self.draft,
            44.0,
            vec![add.into_any_element()],
            vec![send_button().into_any_element()],
        );
        div()
            .id("chat")
            .role(Role::Complementary)
            .aria_label("Chat")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .child(self.header())
            .child(self.empty())
            .child(div().flex_none().p(px(12.0)).child(field))
    }
}
