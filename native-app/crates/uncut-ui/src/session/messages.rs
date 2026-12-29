//! What the window says about edits.

use std::rc::Rc;

use gpui::{Context, SharedString, Window};
use uncut_model::Id;

use super::Session;
use crate::parts::{Popups, Run, Toast};
use crate::timeline::plan::{Reach, delete};

/// What a message about an edit is about. It goes with the next edit and with an undo.
pub const OF_EDIT: &str = "an edit";

impl Session {
    pub fn say(text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.into();
        window.defer(cx, move |window, cx| {
            Popups::toast(Toast::new(text), window, cx);
        });
    }

    /// Says what an edit did or why it wasn't made. `stranded`: what it left over deleted clips.
    pub(super) fn tell(
        text: SharedString,
        stranded: Vec<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut toast = Toast::new(text).about(OF_EDIT);
        if !stranded.is_empty() {
            let name = match stranded.len() {
                1 => "Delete it too",
                _ => "Delete them too",
            };
            toast = toast.action(name, Self::delete_later(stranded, cx));
        }
        window.defer(cx, move |window, cx| {
            Popups::toast(toast, window, cx);
        });
    }

    fn delete_later(items: Vec<Id>, cx: &mut Context<Self>) -> Run {
        let this = cx.entity();
        Rc::new(move |window, cx| {
            this.update(cx, |session, cx| {
                if let Some(board) = session.kept_board() {
                    session.edit(delete(&board, &items, Reach::Linked), window, cx);
                }
            });
        })
    }

    pub(super) fn end_message(window: &mut Window, cx: &mut Context<Self>) {
        window.defer(cx, |window, cx| Popups::close_about(OF_EDIT, window, cx));
    }
}
