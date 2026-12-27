//! A window without a project and one with a project each come back in the size they were left in.

use std::rc::Rc;

use gpui::{App, Global, Window};
use serde::{Deserialize, Serialize};

use crate::host::{WindowHost, WindowView};
use crate::preferences::{prefer, preferences};

pub type Size = (f32, f32);

const WELCOME: Size = (1000.0, 720.0);
const EDITOR: Size = (1440.0, 900.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSizes {
    welcome: Option<Size>,
    editor: Option<Size>,
}

impl WindowSizes {
    fn of(self, is_open: bool) -> Size {
        match is_open {
            true => self.editor.unwrap_or(EDITOR),
            false => self.welcome.unwrap_or(WELCOME),
        }
    }
}

/// Set when the windows follow the kept sizes and not one that was asked for.
struct Follows(bool);

impl Global for Follows {}

pub fn install(follows: bool, cx: &mut App) {
    cx.set_global(Follows(follows));
}

fn follows(cx: &App) -> bool {
    cx.global::<Follows>().0
}

/// How large a new window is.
pub fn first(is_open: bool, asked: Size, cx: &App) -> Size {
    match follows(cx) {
        true => preferences(cx).window_sizes.of(is_open),
        false => asked,
    }
}

/// The window has a project now, or none any more. GPUI misses a new size while it updates the
/// window, so it is set right after.
pub fn fit(
    is_open: bool,
    least: (f64, f64),
    host: Rc<dyn WindowHost>,
    view: WindowView,
    window: &mut Window,
    cx: &App,
) {
    window
        .spawn(cx, async move |cx| {
            let wanted = cx.update(|window, cx| {
                let is_free = follows(cx) && !window.is_fullscreen();
                is_free.then(|| preferences(cx).window_sizes.of(is_open))
            });
            let Ok(wanted) = wanted else { return };
            host.set_least_size(view, least);
            if let Some((width, height)) = wanted {
                host.set_size(view, (width.into(), height.into()));
            }
        })
        .detach();
}

pub fn keep(is_open: bool, window: &Window, cx: &mut App) {
    if !follows(cx) || window.is_fullscreen() {
        return;
    }
    let size = window.viewport_size();
    let size = Some((size.width.into(), size.height.into()));
    prefer(cx, |it| match is_open {
        true => it.window_sizes.editor = size,
        false => it.window_sizes.welcome = size,
    });
}
