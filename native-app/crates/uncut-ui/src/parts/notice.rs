use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Button, icon, readable, words};
use crate::assets::Icon;
use crate::theme;

const SIGN: f32 = 14.0;

/// What went wrong, looking the same in every panel: a sign, the words, and the button that helps.
#[derive(IntoElement)]
pub struct Notice {
    id: ElementId,
    text: SharedString,
    help: Option<Button>,
    /// For when the first one wasn't enough.
    then: Option<Button>,
    is_help_beside: bool,
    close: Option<Button>,
}

impl Notice {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            help: None,
            then: None,
            is_help_beside: false,
            close: None,
        }
    }

    pub fn help(mut self, help: impl Into<Option<Button>>) -> Self {
        self.help = help.into().map(dense);
        self
    }

    /// Another button after the one that helps.
    pub fn then(mut self, then: impl Into<Option<Button>>) -> Self {
        self.then = then.into().map(dense);
        self
    }

    /// The button stands at the end of the row, where there is room for it.
    pub fn beside(mut self) -> Self {
        self.is_help_beside = true;
        self
    }

    pub fn close(mut self, close: Button) -> Self {
        self.close = Some(close.height(theme::DENSE).icon_size(12.0));
        self
    }
}

fn dense(button: Button) -> Button {
    button.size(theme::SMALL).height(theme::DENSE)
}

impl RenderOnce for Notice {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (below, beside) = match self.is_help_beside {
            true => (None, self.help),
            false => (self.help, None),
        };
        let is_row = beside.is_some() || self.close.is_some();
        let sign = icon(Icon::Warning, SIGN, theme::WARNING);
        let sign = div().flex_none().pt(px(2.0)).child(sign);
        let text = readable("words", self.text.clone(), theme::BODY, theme::TEXT_2).flex_1();
        let line = div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap(px(8.0))
            .child(sign)
            .child(text);
        let below = below.map(|help| {
            let row = div().flex().flex_wrap().gap(px(8.0)).pl(px(SIGN + 8.0));
            row.child(help).children(self.then)
        });
        div()
            .id(self.id)
            .role(Role::Alert)
            .aria_label(self.text)
            .w_full()
            .flex()
            .gap(px(8.0))
            .when(is_row, |it| it.items_center())
            .when(!is_row, |it| it.flex_col())
            .child(line)
            .children(below)
            .children(beside)
            .children(self.close)
    }
}

/// The same in one line, for rows.
pub fn notice_line(text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(text.clone())
        .role(Role::Alert)
        .aria_label(text.clone())
        .flex()
        .items_center()
        .gap(px(4.0))
        .min_w_0()
        .child(icon(Icon::Warning, 12.0, theme::WARNING))
        .child(words(text, theme::SMALL, theme::TEXT_2).truncate())
}
