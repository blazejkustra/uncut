//! Who has the keyboard when the control that had it goes away.

use std::time::Duration;

use gpui::{Context, FocusHandle, Keystroke, Window};

use super::Shell;

const FIELD_SHOWS_WITHIN: Duration = Duration::from_millis(150);

impl Shell {
    pub(super) fn keep_keyboard(window: &mut Window, cx: &mut Context<Self>) {
        cx.on_focus_lost(window, |this, window, cx| {
            let around = window.focus_lost_restore_target(cx);
            let library = &this.regions.library;
            this.is_left_in_library = around.is_some_and(|it| library.contains(&it, window));
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(FIELD_SHOWS_WITHIN).await;
                this.update_in(cx, Self::take_lost_focus).ok();
            })
            .detach();
        })
        .detach();
        let (this, here) = (cx.weak_entity(), window.window_handle());
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == here {
                this.update(cx, |this, cx| this.catch_key(&event.keystroke, window, cx))
                    .ok();
            }
        });
        cx.on_release(move |_, _| drop(keys)).detach();
    }

    /// GPUI sends the keys of a window without a focused control past everything in it. This one
    /// goes to who gets the keyboard next. A field that is about to show gets the keys after it.
    fn catch_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        let has_it = focused.as_ref().is_some_and(|it| it.is_rendered(window));
        if has_it || key.is_modifier_key() {
            return;
        }
        let next = self.next_with_keyboard(window, cx);
        if !next.is_rendered(window) {
            return;
        }
        cx.stop_propagation();
        window.focus(&next, cx);
        let key = key.clone();
        window.defer(cx, move |window, cx| {
            window.dispatch_keystroke(key, cx);
            if let Some(field) = focused.filter(|_| next.is_focused(window)) {
                window.focus(&field, cx);
            }
        });
    }

    /// What lies over the panels, or the library for what was pressed in it, or the window.
    fn next_with_keyboard(&self, window: &Window, cx: &Context<Self>) -> FocusHandle {
        let popups = self.models.popups.read(cx);
        let library = self.regions.library.clone();
        let library = Some(library).filter(|it| self.is_left_in_library && it.is_rendered(window));
        popups
            .top(cx)
            .or(library)
            .unwrap_or_else(|| popups.home.clone())
    }

    /// A focused control can go away. A field that is about to show keeps the keyboard, and the
    /// keys pressed in the library stay there.
    fn take_lost_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        let is_lost = focused.is_none_or(|focus| !focus.is_rendered(window));
        if is_lost && !self.models.popups.read(cx).is_open() {
            let next = self.next_with_keyboard(window, cx);
            window.focus(&next, cx);
        }
    }
}
