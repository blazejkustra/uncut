//! Files from other apps over the window.

use gpui::{
    Context, ExternalPaths, IntoElement, MouseMoveEvent, ParentElement as _, PlatformInput,
    Styled as _, Window, div, px,
};
use uncut_protocol::Import;

use super::Shell;
use crate::desk::Models;
use crate::parts::{Look as _, words};
use crate::theme;
use crate::timeline::lanes::{import_files, names_of};

/// Files dropped on the element are imported.
pub fn takes_files<E: gpui::InteractiveElement>(element: E, models: &Models) -> E {
    let models = models.clone();
    element.on_drop(move |paths: &ExternalPaths, window, cx| {
        let import = Import {
            paths: names_of(paths),
            drop: None,
        };
        import_files(&models, import, window, cx);
    })
}

/// After a key GPUI takes nothing for hovered until the mouse moves, and files from another app
/// don't count as that: nobody would take them.
pub fn hover_again(moved: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Shell>) {
    if window.last_input_was_keyboard() {
        let moved = PlatformInput::MouseMove(moved.clone());
        window.defer(cx, move |window, cx| {
            window.dispatch_event(moved, cx);
        });
    }
}

/// Shows while files are held over the window.
pub fn drop_hint(is_open: bool) -> impl IntoElement {
    let (what, more) = match is_open {
        true => (
            "Drop to add to the project",
            "On the timeline it also goes where you let go",
        ),
        false => (
            "Drop to start with this footage",
            "Then say what to make of it, or leave that for later",
        ),
    };
    let plate = div()
        .popover()
        .rounded(theme::RADIUS_BLOCK)
        .px(px(16.0))
        .py(px(10.0))
        .child(words(what, theme::BODY, theme::TEXT))
        .child(words(more, theme::SMALL, theme::TEXT_2));
    div()
        .absolute()
        .inset_0()
        .border_2()
        .border_color(theme::ACCENT)
        .flex()
        .justify_center()
        .pt(px(64.0))
        .child(div().child(plate))
}
