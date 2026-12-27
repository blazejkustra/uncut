//! A project that was just made: the message box in the middle until there is something to edit.

use gpui::{
    AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Window, div, px,
};

use super::{Shell, filling, kept, library, link};
use crate::assets::Icon;
use crate::desk::Models;
use crate::layout::{Shape, ViewKind};
use crate::parts::{Button, words};
use crate::theme;

const WIDTH: f32 = 640.0;

pub(super) type Arranged = (ViewKind, Shape);

impl Shell {
    /// Nothing once something landed, a message went out, or the user went to a view.
    pub(super) fn start(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.models.session.read(cx).begins() {
            self.arranged = None;
            return None;
        }
        if self.arranged.is_none() {
            let composer = self.chat.read(cx).composer.clone();
            window.defer(cx, move |window, cx| {
                composer.update(cx, |composer, cx| composer.focus(window, cx));
            });
        }
        let desk = self.models.desk.read(cx);
        let now = (desk.view(), *desk.shape());
        let is_left = *self.arranged.get_or_insert(now) != now;
        if is_left || !self.is_untouched(cx) {
            self.models
                .session
                .update(cx, |session, _| session.end_beginning());
            return None;
        }
        let chat = self.region("chat-panel", "Chat", &self.regions.chat, window);
        let chat = chat.size_full().child(kept(&self.chat, filling(), window));
        Some(chat.into_any_element())
    }

    fn is_untouched(&self, cx: &Context<Self>) -> bool {
        let talk = self.models.talk.read(cx);
        let is_quiet = talk.turns().is_empty()
            && talk.first().is_none()
            && talk.agent().is_none_or(|agent| agent.queued.is_none());
        let session = self.models.session.read(cx);
        let is_empty = session.open().is_some_and(|open| {
            let project = &open.snapshot.project;
            let has_items = project.tracks.iter().any(|track| !track.items.is_empty());
            project.media.is_empty() && !has_items
        });
        is_quiet && is_empty
    }
}

/// The column in the middle, around the parts of the chat.
pub(super) fn centred(models: &Models, parts: Vec<AnyElement>) -> AnyElement {
    let hint = words(
        "Drop footage anywhere, or say what you want to make",
        theme::TITLE,
        theme::TEXT,
    );
    let column = div()
        .w_full()
        .max_w(px(WIDTH))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(div().flex().justify_center().child(hint))
        .children(parts)
        .child(ways(models));
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(px(24.0))
        .bg(theme::PANEL)
        .child(column)
        .into_any_element()
}

fn ways(models: &Models) -> AnyElement {
    let way = |id: &'static str, name: &'static str, icon: Icon| {
        Button::quiet(id, name)
            .with_icon(icon)
            .icon_colour(theme::TEXT_2)
    };
    let (files, address, by_hand) = (models.clone(), models.clone(), models.session.clone());
    div()
        .flex()
        .justify_center()
        .gap(px(8.0))
        .child(
            way("start-import", "Import", Icon::Folder)
                .on_press(move |_, window, cx| library::choose_files(&files, window, cx)),
        )
        .child(
            way("start-link", "From a link", Icon::Link)
                .on_press(move |_, window, cx| link::open(&address, window, cx)),
        )
        .child(
            way("start-by-hand", "Edit by hand", Icon::Blade).on_press(move |_, _, cx| {
                by_hand.update(cx, |session, cx| {
                    session.end_beginning();
                    cx.notify();
                });
            }),
        )
        .into_any_element()
}
