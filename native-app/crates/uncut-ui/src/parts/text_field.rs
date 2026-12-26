use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{Input, InputState};

use super::{Look as _, icon, words};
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

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let border = match (&self.error, is_focused) {
            (Some(_), _) => theme::ERROR,
            (None, true) => theme::ACCENT,
            (None, false) => theme::CLEAR,
        };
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
            .child(bare_input(self.name, &self.input).flex_1());
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(4.0))
            .type_size(theme::BODY)
            .child(field)
            .children(
                self.error
                    .map(|error| words(error, theme::SMALL, theme::ERROR).whitespace_normal()),
            )
    }
}
