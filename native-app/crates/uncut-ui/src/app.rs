//! Starts the app and opens its windows.

#[cfg(feature = "driver")]
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, AppContext as _, Bounds, Global, QuitMode, TitlebarOptions, Window, WindowBounds,
    WindowOptions, point, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::assets::{Assets, load_fonts};
use crate::environments;
use crate::host::{Outside, WindowHost, WindowView};
use crate::leaving;
use crate::motion;
use crate::preferences::{self, Keeper};
use crate::routing::{self, Wishes};
use crate::setup::{self, Setup};
use crate::shell::window_tabs::GROUP;
use crate::shell::{Shell, WELCOME_LEAST, menus};
use crate::theme;
use crate::updates::{self, StartUpdates};
use crate::window_size;

pub struct Options {
    /// Makes what a new window works with.
    pub connect: Rc<dyn Fn() -> Outside>,
    /// For the windows without a project.
    pub host: Rc<dyn WindowHost>,
    pub setup: Arc<dyn Setup>,
    pub keeper: Arc<dyn Keeper>,
    pub updates: StartUpdates,
    /// When it looks for the first update, for a rehearsal.
    pub first_check: Option<Duration>,
    /// Gets the way to ask the windows to open something, from any thread.
    pub wishes: Box<dyn FnOnce(Wishes)>,
    /// Ends what the windows worked with, when the app quits.
    pub quit: Rc<dyn Fn()>,
    /// The folder of the project the first window opens.
    pub project: Option<String>,
    /// The first window's size in points.
    pub size: (f32, f32),
    /// The windows come back in the sizes they were left in, and `size` doesn't count.
    pub remembers_sizes: bool,
    /// Where the test driver listens. The windows then stay behind and never take the focus.
    #[cfg(feature = "driver")]
    pub driver: Option<PathBuf>,
}

struct Start(Options);

/// Projects that windows are to open as soon as they are there.
#[derive(Default)]
struct Wanted(Vec<String>);

impl Global for Wanted {}

impl Global for Start {}

impl Start {
    fn is_driven(&self) -> bool {
        #[cfg(feature = "driver")]
        return self.0.driver.is_some();
        #[cfg(not(feature = "driver"))]
        false
    }
}

/// Runs until the app quits.
pub fn run(mut options: Options) {
    let app = gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed);
    let asked = routing::listen(&app);
    std::mem::replace(&mut options.wishes, Box::new(|_| ()))(asked.0);
    app.run(move |cx| {
        gpui_kit::init(cx);
        if let Err(error) = load_fonts(cx) {
            eprintln!("The fonts did not load: {error}");
        }
        theme::install(cx);
        #[cfg(feature = "driver")]
        let driver = options.driver.clone();
        preferences::install(options.keeper.clone(), cx);
        setup::install(options.setup.clone(), cx);
        environments::follow(cx);
        let quit = options.quit.clone();
        cx.on_app_quit(move |_| {
            quit();
            async {}
        })
        .detach();
        cx.set_global(Wanted(options.project.clone().into_iter().collect()));
        let start = std::mem::replace(&mut options.updates, Box::new(|_| Err("".into())));
        updates::install(start, options.first_check, cx);
        window_size::install(options.remembers_sizes, cx);
        cx.set_global(Start(options));
        menus::install(cx);
        leaving::install(cx);
        motion::install(cx);
        routing::install(asked.1, cx);
        open_window(cx);
        #[cfg(feature = "driver")]
        if let Some(socket) = driver {
            crate::driver::listen(&socket, cx);
        }
    });
}

fn window_options(is_driven: bool, wanted: (f32, f32), cx: &mut App) -> WindowOptions {
    let wanted = size(px(wanted.0), px(wanted.1));
    let bounds = match is_driven {
        true => Bounds::new(point(px(0.0), px(40.0)), wanted),
        false => {
            routing::beside_front(wanted, cx).unwrap_or_else(|| Bounds::centered(None, wanted, cx))
        }
    };
    let (width, height) = WELCOME_LEAST;
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(width as f32), px(height as f32))),
        titlebar: Some(TitlebarOptions {
            title: Some("Uncut".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.0), px(15.0))),
        }),
        app_owns_titlebar_drag: true,
        focus: !is_driven,
        show: !is_driven,
        inactive_frame_interval: None,
        tabbing_identifier: Some(GROUP.to_string()),
        ..WindowOptions::default()
    }
}

pub fn is_driven(cx: &App) -> bool {
    cx.global::<Start>().is_driven()
}

/// For windows without a project.
pub fn host_of_app(cx: &App) -> Rc<dyn WindowHost> {
    cx.global::<Start>().0.host.clone()
}

pub fn open_window(cx: &mut App) {
    open_window_then(|_| {}, cx);
}

/// `then` comes when the window is there, or couldn't be opened.
pub fn open_window_then(then: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    let start = cx.global::<Start>();
    let (is_driven, wanted) = (start.is_driven(), start.0.size);
    let outside = (start.0.connect)();
    let project = cx.global_mut::<Wanted>().0.pop();
    let wanted = window_size::first(project.is_some(), wanted, cx);
    let options = window_options(is_driven, wanted, cx);
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        let view = view_of(window).expect("a window of macOS has a view");
        let host = outside.host.clone();
        let shell = cx.new(|cx| Shell::new(outside, view, window, cx));
        routing::add(&shell, window, cx);
        if is_driven {
            window.defer(cx, move |_, _| host.show_without_focus(view));
        }
        if let Some(dir) = project {
            let session = shell.read(cx).models.session.clone();
            session.update(cx, |session, cx| session.open_at(dir, window, cx));
        }
        #[cfg(feature = "driver")]
        crate::driver::add_window(&shell, view, window, cx);
        shell
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opened.await {
            eprintln!("The window did not open: {error}");
        }
        cx.update(then);
    })
    .detach();
}

/// Opens a project in a window of its own.
pub fn open_in_new_window(dir: String, cx: &mut App) {
    cx.global_mut::<Wanted>().0.push(dir);
    open_window(cx);
}

/// GPUI's view in this window.
pub fn view_of(window: &Window) -> Option<WindowView> {
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let view: NonNull<_> = handle.ns_view;
    // SAFETY: GPUI's view lives as long as its window, and so do the owners of this value.
    Some(unsafe { WindowView::new(view) })
}
