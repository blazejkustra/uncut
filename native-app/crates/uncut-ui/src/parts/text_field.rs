use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{Input, InputState};

use super::{Button, Look as _, icon, sentence};
use crate::assets::Icon;
use crate::theme;

#[derive(IntoElement)]
pub struct TextField {
    name: SharedString,
    input: Entity<InputState>,
    icon: Option<Icon>,
    error: Option<SharedString>,
    height: f32,
}

impl TextField {
    pub fn new(name: impl Into<SharedString>, input: &Entity<InputState>) -> Self {
        Self {
            name: name.into(),
            input: input.clone(),
            icon: None,
            error: None,
            height: theme::CONTROL,
        }
    }

    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn error(mut self, error: Option<SharedString>) -> Self {
        self.error = error;
        self
    }
}

/// The kit's input without its own frame.
pub fn bare_input(name: SharedString, input: &Entity<InputState>) -> Input {
    Input::new(input)
        .appearance(false)
        .bordered(false)
        .focus_bordered(false)
        .aria_label(name)
}

fn clear_button(input: Entity<InputState>) -> impl IntoElement {
    Button::icon("clear", Icon::Close, "Clear the search")
        .icon_size(12.0)
        .height(theme::DENSE)
        .on_press(move |_, window, cx| {
            input.update(cx, |input, cx| {
                input.clean(window, cx);
                input.focus(window, cx);
            });
        })
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let border = match (&self.error, is_focused) {
            (Some(_), _) => theme::ERROR,
            (None, true) => theme::ACCENT,
            (None, false) => theme::CLEAR,
        };
        let has_words = !self.input.read(cx).value().is_empty();
        let is_search = self.icon == Some(Icon::Search);
        let clear = (is_search && has_words).then(|| clear_button(self.input.clone()));
        let field = div()
            .flex()
            .items_center()
            .gap(px(if self.icon.is_some() { 0.0 } else { 6.0 }))
            .h(px(self.height))
            .when(self.icon.is_some(), |it| it.pl(px(8.0)))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .border_1()
            .border_color(border)
            .when(!is_focused && self.error.is_none(), |it| {
                it.hover(|style| style.border_color(theme::BORDER_STRONG))
            })
            .cursor_text()
            .children(self.icon.map(|name| icon(name, 14.0, theme::TEXT_3)))
            .child(bare_input(self.name, &self.input).flex_1())
            .children(clear);
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(4.0))
            .type_size(theme::BODY)
            .child(field)
            .children(
                self.error
                    .map(|error| sentence(error, theme::SMALL, theme::ERROR).role(Role::Alert)),
            )
    }
}
