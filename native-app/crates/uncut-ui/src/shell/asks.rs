//! What menus and the picture ask of the panels.

use gpui::{Context, Window};
use uncut_model::Id;

use super::Shell;
use super::inspector::Inspector;
use crate::commands::act;
use crate::layout::Panel;
use crate::menus::Act;

impl Shell {
    fn show_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_shown = self.models.desk.read(cx).goal(window).chat > 0.0;
        if !is_shown {
            act(Act::Chat, &self.models, window, cx);
        }
    }

    pub(super) fn show_work(&mut self, agent: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_chat(window, cx);
        self.models
            .talk
            .update(cx, |talk, cx| talk.show_work(agent, cx));
        self.chat.read(cx).to_latest();
    }

    /// The message field gets the keyboard, in a chat that shows.
    pub(super) fn write_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_chat(window, cx);
        let composer = self.chat.read(cx).composer.clone();
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    }

    fn show_inspector(&self, window: &mut Window, cx: &mut Context<Self>) {
        let still = self.models.is_still(cx);
        self.models.desk.update(cx, |desk, cx| {
            if !desk.is_open(Panel::Inspector, window) {
                desk.toggle(Panel::Inspector, still, window, cx);
            }
        });
    }

    /// The fields of a component get the keyboard, in an Inspector that shows.
    pub(super) fn write_component(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.show_inspector(window, cx);
        self.inspector
            .update(cx, |inspector, cx| inspector.write_words(id, cx));
    }

    /// The translated card at the playhead gets the keyboard, in an Inspector that shows.
    pub(super) fn write_translation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_inspector(window, cx);
        self.inspector.update(cx, Inspector::write_translation);
    }
}
