//! Copies of the project that a turn made or worked on: which one changed, how, and the way to it.

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Chat;
use super::change::count;
use crate::agent::{ProjectCopy, Turn};
use crate::parts::{Button, words};
use crate::routing;
use crate::theme;

fn told(copy: &ProjectCopy) -> String {
    match (copy.is_new, copy.edits.len()) {
        (true, 0) => "New copy".to_string(),
        (true, edits) => format!("New copy, {}", count(edits)),
        (false, edits) => count(edits),
    }
}

impl Chat {
    pub(super) fn copies(&self, turn: &Turn, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let copies = turn.copies.iter();
        copies.map(|copy| self.copy(turn, copy, cx)).collect()
    }

    fn copy(&self, turn: &Turn, copy: &ProjectCopy, cx: &mut Context<Self>) -> AnyElement {
        let told = told(copy);
        let list = format!("{}-{}", turn.id, copy.dir);
        let shows_edits = self.models.talk.read(cx).is_open(&list);
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                words(copy.name.clone(), theme::BODY, theme::TEXT)
                    .font_weight(theme::MEDIUM)
                    .min_w_0()
                    .truncate(),
            )
            .child(words(told.clone(), theme::SMALL, theme::TEXT_2).flex_none());
        let lines = copy.edits.iter().filter(|_| shows_edits).map(|line| {
            words(self.named(line, cx), theme::SMALL, theme::TEXT_2).whitespace_normal()
        });
        let label = if shows_edits {
            "Hide edits"
        } else {
            "Show edits"
        };
        let talk = self.models.talk.clone();
        let show = Button::quiet("show-copy-edits", label)
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .on_press(move |_, _, cx| talk.update(cx, |talk, cx| talk.toggle(&list, cx)));
        let dir = copy.dir.clone();
        let open = Button::secondary("open-copy", "Open")
            .named(format!("Open {}", copy.name))
            .size(theme::SMALL)
            .on_press(move |_, window, cx| {
                routing::open(dir.clone(), Some(window.window_handle().window_id()), cx);
            });
        div()
            .id(SharedString::from(format!("copy-{}", copy.dir)))
            .role(Role::Group)
            .aria_label(format!("{}, {told}", copy.name))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(12.0))
            .rounded(theme::RADIUS_BLOCK)
            .border_1()
            .border_color(theme::BORDER)
            .child(head)
            .children(lines)
            .child(
                div()
                    .flex()
                    .items_center()
                    .ml(px(-8.0))
                    .children((!copy.edits.is_empty()).then_some(show))
                    .child(div().flex_1())
                    .child(open),
            )
            .into_any_element()
    }
}
