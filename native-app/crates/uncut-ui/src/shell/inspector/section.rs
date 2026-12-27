//! A part of the Inspector that opens and closes.

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Inspector;
use crate::assets::Icon;
use crate::parts::{icon, ring, words};
use crate::theme;

pub struct Section {
    pub name: SharedString,
    rows: Vec<AnyElement>,
    beside: Option<AnyElement>,
}

impl Section {
    pub fn new(name: impl Into<SharedString>, rows: Vec<AnyElement>) -> Self {
        Self {
            name: name.into(),
            rows,
            beside: None,
        }
    }

    /// A control at the end of the title.
    pub fn beside(mut self, control: impl IntoElement) -> Self {
        self.beside = Some(control.into_any_element());
        self
    }

    pub fn draw(self, is_open: bool, cx: &mut Context<Inspector>) -> AnyElement {
        let Self { name, rows, beside } = self;
        let is_empty = rows.is_empty();
        let arrow = match is_open && !is_empty {
            true => Icon::ChevronDown,
            false => Icon::ChevronRight,
        };
        let title = div()
            .id(name.clone())
            .role(Role::Button)
            .aria_label(name.clone())
            .aria_expanded(is_open && !is_empty)
            .tab_index(0)
            .flex()
            .flex_1()
            .items_center()
            .gap(px(4.0))
            .h(px(28.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .focus_visible(ring)
            .child(icon(arrow, 12.0, theme::TEXT_3))
            .child(words(name.clone(), theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle(&name, cx);
                cx.notify();
            }));
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(title)
            .children(beside);
        let body = is_open.then(|| div().flex().flex_col().pl(px(16.0)).children(rows));
        div()
            .flex()
            .flex_col()
            .pb(px(8.0))
            .child(head)
            .children(body)
            .into_any_element()
    }
}
