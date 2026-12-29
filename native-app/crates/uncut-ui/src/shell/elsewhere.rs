//! What a window says and asks when its project is on another computer.

use gpui::{AnyElement, App, Context, Window};

use super::Shell;
use crate::away::strip;
use crate::exports::Exports;

impl Shell {
    /// Asks again for what the other computer couldn't answer before.
    pub(super) fn arrive(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.models.exports.update(cx, Exports::greet);
        if !self.is_open(cx) {
            self.welcome
                .update(cx, |welcome, cx| welcome.refresh(window, cx));
        }
    }

    /// About the computer the project is on, when that is another one.
    pub(super) fn notices(&self, cx: &App) -> Vec<AnyElement> {
        let away = self.away.as_ref();
        away.map(|away| strip(away, cx)).unwrap_or_default()
    }
}
