use std::rc::Rc;

use gpui::accesskit::Toggled;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::{Tip, ring};
use crate::theme;

type OnFlip = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// A setting that applies at once.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    name: SharedString,
    is_on: bool,
    disabled: Option<SharedString>,
    on_flip: OnFlip,
}

impl Switch {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        is_on: bool,
        on_flip: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            is_on,
            disabled: None,
            on_flip: Rc::new(on_flip),
        }
    }

    /// The reason it can't be used, if it can't.
    pub fn disabled(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.disabled = reason.map(Into::into);
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (is_on, enabled) = (self.is_on, self.disabled.is_none());
        let ground = match (is_on, enabled) {
            (true, true) => theme::ACCENT,
            (true, false) => theme::DISABLED,
            (false, _) => theme::SEGMENT,
        };
        let knob = if enabled { theme::WHITE } else { theme::TEXT_3 };
        let flip = self.on_flip;
        div()
            .id(self.id)
            .role(Role::Switch)
            .aria_label(self.name.clone())
            .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .w(px(32.0))
            .h(px(18.0))
            .p(px(2.0))
            .rounded_full()
            .bg(ground)
            .when(is_on, |it| it.justify_end())
            .focus_visible(ring)
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .map(|it| match self.disabled {
                None => it
                    .cursor_pointer()
                    .on_click(move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        flip(!is_on, window, cx);
                    }),
                Some(reason) => it
                    .cursor_not_allowed()
                    .aria_description(format!("Unavailable. {reason}"))
                    .tooltip(Tip::view(self.name, SharedString::default(), Some(reason)))
                    .tooltip_show_delay(theme::TOOLTIP_AFTER),
            })
            .child(div().size(px(14.0)).rounded_full().bg(knob))
    }
}
