//! Who has the keyboard when the control that had it goes away.

use std::time::Duration;

use gpui::{App, Context, FocusHandle, Keystroke, Window};

use super::Shell;
use crate::parts::popups;

const FIELD_SHOWS_WITHIN: Duration = Duration::from_millis(150);

/// Keys go to the topmost of what lies over the panels, wherever the keyboard was left.
///
/// GPUI sends the keys of a window without a focused control past everything in it. Such a key goes
/// to who gets the keyboard next. A field that is about to show gets the keys after it.
pub fn catch_keys<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    next: fn(&T, &Window, &Context<T>) -> FocusHandle,
) {
    let (this, here) = (cx.weak_entity(), window.window_handle());
    let keys = cx.intercept_keystrokes(move |event, window, cx| {
        let focused = window.focused(cx);
        let popups = popups(window, cx).read(cx);
        let is_covered = popups.is_open() && !popups.have_focus(window, cx);
        let is_there = focused.as_ref().is_some_and(|it| it.is_rendered(window));
        let has_it = is_there && !is_covered;
        if window.window_handle() != here || has_it || event.keystroke.is_modifier_key() {
            return;
        }
        let Ok(next) = this.update(cx, |this, cx| next(this, window, cx)) else {
            return;
        };
        if next.is_rendered(window) {
            cx.stop_propagation();
            let about_to_show = focused.filter(|_| !is_there);
            hand_over(&event.keystroke, next, about_to_show, window, cx);
        }
    });
    cx.on_release(move |_, _| drop(keys)).detach();
}

fn hand_over(
    key: &Keystroke,
    next: FocusHandle,
    field: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    window.focus(&next, cx);
    let key = key.clone();
    window.defer(cx, move |window, cx| {
        window.dispatch_keystroke(key, cx);
        if let Some(field) = field.filter(|_| next.is_focused(window)) {
            window.focus(&field, cx);
        }
    });
}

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
        catch_keys(window, cx, Self::next_with_keyboard);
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
