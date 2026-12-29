//! What the Edit menu does in the window, when no field takes it.

use gpui::{Context, Div, InteractiveElement as _, Stateful};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

use super::Shell;
use super::dropping::paste_footage;
use super::notes::paste_notes;
use crate::clipboard::{import_copied, of_system};
use crate::commands::act;
use crate::menus::{Act, copy_text_or_clips};
use crate::slip::Slip;

impl Shell {
    pub(super) fn with_edit_actions(
        &self,
        root: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !self.is_open(cx) {
            return root.on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(copied) = of_system(cx) {
                    paste_footage(&copied, &this.welcome, window, cx);
                }
            }));
        }
        root.on_action(cx.listener(|this, _: &Undo, window, cx| {
            if this.models.slip.read(cx).is_open() {
                this.models.slip.update(cx, Slip::undo);
                return;
            }
            let session = this.models.session.clone();
            session.update(cx, |session, cx| session.undo(window, cx));
        }))
        .on_action(cx.listener(|this, _: &Redo, window, cx| {
            if this.models.slip.read(cx).is_open() {
                this.models.slip.update(cx, Slip::redo);
                return;
            }
            let session = this.models.session.clone();
            session.update(cx, |session, cx| session.redo(window, cx));
        }))
        .on_action(cx.listener(|this, _: &Cut, window, cx| {
            if !this.is_in_library(window, cx) {
                act(Act::Cut, &this.models, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Copy, window, cx| {
            copy_text_or_clips(&this.models, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Paste, window, cx| {
            if paste_notes(&this.models, window, cx) {
                return;
            }
            let copied = of_system(cx);
            if !import_copied(copied, &this.models, window, cx) {
                act(Act::Paste, &this.models, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
            act(Act::SelectAll, &this.models, window, cx);
        }))
    }
}
