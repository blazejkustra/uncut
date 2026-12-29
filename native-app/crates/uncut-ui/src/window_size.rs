//! A window without a project and one with a project each come back in the size they were left in,
//! and Welcome where it was.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, AsyncWindowContext, Global, Window};
use serde::{Deserialize, Serialize};

use crate::host::{Corner, WindowHost, WindowView};
use crate::preferences::{prefer, preferences};

pub type Size = (f32, f32);

const WELCOME: Size = (1000.0, 720.0);
const EDITOR: Size = (1440.0, 900.0);
/// The smallest window for the welcome screen and for an open project.
pub const WELCOME_LEAST: (f64, f64) = (760.0, 560.0);
const EDITOR_LEAST: (f64, f64) = (960.0, 600.0);
const LOOK: Duration = Duration::from_millis(50);
/// Longer than macOS takes for the way out of the full screen.
const MOST_LOOKS: usize = 60;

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

/// Where a window stands, and where it stood before it had a project.
pub struct Stand {
    host: Rc<dyn WindowHost>,
    view: WindowView,
    has_project: bool,
    welcome: Option<Corner>,
    /// What changes the window now isn't the user.
    is_moving: Rc<Cell<bool>>,
}

impl Stand {
    pub fn new(host: Rc<dyn WindowHost>, view: WindowView) -> Self {
        Self {
            host,
            view,
            has_project: false,
            welcome: None,
            is_moving: Rc::default(),
        }
    }

    /// The window was made for a project, so it never stood where Welcome does.
    pub fn starts_with_project(&mut self) {
        self.has_project = true;
    }

    /// The window has a project now, another one, or none any more. GPUI misses a new size while it
    /// updates the window, so it is set right after.
    pub fn fit(&mut self, has_project: bool, window: &mut Window, cx: &App) {
        if has_project && !self.has_project {
            self.welcome = self.host.corner(self.view);
        }
        self.has_project = has_project;
        self.is_moving.set(true);
        let (host, view, welcome) = (self.host.clone(), self.view, self.welcome);
        let is_moving = self.is_moving.clone();
        let is_out = match has_project {
            true => None,
            false => host.leaves_full_screen(view),
        };
        window
            .spawn(cx, async move |cx| {
                if let Some(is_out) = is_out {
                    wait_for(&is_out, cx).await;
                }
                let wanted = cx.update(|window, cx| {
                    let is_free = follows(cx) && !window.is_fullscreen();
                    is_free.then(|| preferences(cx).window_sizes.of(has_project))
                });
                let Ok(wanted) = wanted else { return };
                let least = if has_project {
                    EDITOR_LEAST
                } else {
                    WELCOME_LEAST
                };
                host.set_least_size(view, least);
                if let Some((width, height)) = wanted {
                    let size = (width.into(), height.into());
                    match has_project {
                        true => host.set_size(view, size),
                        false => host.stand(view, size, welcome),
                    }
                }
                is_moving.set(false);
            })
            .detach();
    }

    pub fn keep(&self, window: &Window, cx: &mut App) {
        if self.is_moving.get() || !follows(cx) || window.is_fullscreen() {
            return;
        }
        let size = window.viewport_size();
        let size = Some((size.width.into(), size.height.into()));
        let has_project = self.has_project;
        prefer(cx, |it| match has_project {
            true => it.window_sizes.editor = size,
            false => it.window_sizes.welcome = size,
        });
    }
}

async fn wait_for(is_so: &Cell<bool>, cx: &mut AsyncWindowContext) {
    for _ in 0..MOST_LOOKS {
        if is_so.get() {
            return;
        }
        cx.background_executor().timer(LOOK).await;
    }
}
