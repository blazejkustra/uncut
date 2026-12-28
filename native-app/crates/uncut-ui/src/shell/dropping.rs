//! Files and links from other apps over the window.

use std::path::PathBuf;

use gpui::{
    App, ClipboardItem, Context, Entity, ExternalPaths, FileDropEvent, IntoElement, MouseMoveEvent,
    ParentElement as _, PlatformInput, Styled as _, Window, div, point, px,
};
use uncut_protocol::Import;

use super::welcome::Welcome;
use super::{Shell, link};
use crate::away::bring_footage;
use crate::clipboard::files_of;
use crate::desk::Models;
use crate::host::{LinkDrag, WindowView};
use crate::parts::{Look as _, words};
use crate::theme;
use crate::timeline::lanes::{import_from_this_mac, names_of};

/// GPUI has drops of files only, so a link comes as the path of one.
pub fn link_of(paths: &ExternalPaths) -> Option<String> {
    let [path] = paths.paths() else { return None };
    let text = path.to_str()?;
    let is_link = text.starts_with("https://") || text.starts_with("http://");
    is_link.then(|| text.to_string())
}

/// Links dragged over the window go where files do.
pub fn hear_links(models: &Models, view: WindowView, window: &Window, cx: &mut Context<Shell>) {
    let (handle, cx_now) = (window.window_handle(), cx.to_async());
    let (session, popups) = (models.session.downgrade(), models.popups.downgrade());
    let can_take = move |cx: &App| {
        let is_open = session
            .upgrade()
            .is_some_and(|it| it.read(cx).open().is_some());
        is_open && !popups.upgrade().is_some_and(|it| it.read(cx).has_sheet())
    };
    let tell = move |drag: LinkDrag| {
        let event = as_file(drag);
        let is_over = !matches!(event, FileDropEvent::Exited);
        let mut cx = cx_now.clone();
        let taken = handle.update(&mut cx, |_, window, cx| {
            let takes = !is_over || can_take(cx);
            if takes {
                window.dispatch_event(PlatformInput::FileDrop(event), cx);
            }
            takes
        });
        taken.unwrap_or(false)
    };
    models.host.take_links(view, Box::new(tell));
}

fn as_file(drag: LinkDrag) -> FileDropEvent {
    let place = |(x, y): (f64, f64)| point(px(x as f32), px(y as f32));
    match drag {
        LinkDrag::Entered { link, at } => FileDropEvent::Entered {
            position: place(at),
            paths: ExternalPaths([PathBuf::from(link)].into_iter().collect()),
        },
        LinkDrag::Moved { at } => FileDropEvent::Pending {
            position: place(at),
        },
        LinkDrag::Dropped { at } => FileDropEvent::Submit {
            position: place(at),
        },
        LinkDrag::Left => FileDropEvent::Exited,
    }
}

/// Files dropped on the element are imported.
pub fn takes_files<E: gpui::InteractiveElement>(element: E, models: &Models) -> E {
    let models = models.clone();
    element.on_drop(move |paths: &ExternalPaths, window, cx| {
        if let Some(dropped) = link_of(paths) {
            link::open_with(&models, &dropped, None, window, cx);
            return;
        }
        let import = Import {
            paths: names_of(paths),
            drop: None,
        };
        import_from_this_mac(&models, import, window, cx);
    })
}

/// Files that were copied in the Finder join the footage. False when there are none.
pub fn paste_footage(
    item: &ClipboardItem,
    welcome: &Entity<Welcome>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let files = files_of(item);
    if files.is_empty() {
        return false;
    }
    let files = ExternalPaths(files.iter().map(Into::into).collect());
    let welcome = welcome.clone();
    window.defer(cx, move |window, cx| {
        add_from_this_mac(&files, &welcome, window, cx)
    });
    true
}

pub fn add_from_this_mac(
    files: &ExternalPaths,
    welcome: &Entity<Welcome>,
    window: &mut Window,
    cx: &mut App,
) {
    bring_footage(files, window, cx, |files, window, cx| {
        welcome.update(cx, |welcome, cx| welcome.add_footage(files, window, cx));
    });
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
