//! Starts the app and opens its windows.

#[cfg(feature = "driver")]
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext as _, Bounds, Global, QuitMode, TitlebarOptions, WeakEntity, Window,
    WindowBounds, WindowOptions, point, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::assets::{Assets, load_fonts};
use crate::host::{Outside, WindowHost, WindowView};
use crate::preferences::{self, Keeper};
use crate::session::Session;
use crate::setup::{self, Setup};
use crate::shell::{Shell, WELCOME_LEAST, menus};
use crate::theme;

pub struct Options {
    /// Makes what a new window works with.
    pub connect: Rc<dyn Fn() -> Outside>,
    /// For the windows without a project.
    pub host: Rc<dyn WindowHost>,
    pub setup: Arc<dyn Setup>,
    pub keeper: Arc<dyn Keeper>,
    /// Ends what the windows worked with, when the app quits.
    pub quit: Rc<dyn Fn()>,
    /// The folder of the project the first window opens.
    pub project: Option<String>,
    /// The first window's size in points.
    pub size: (f32, f32),
    /// Where the test driver listens. The windows then stay behind and never take the focus.
    #[cfg(feature = "driver")]
    pub driver: Option<PathBuf>,
}

struct Start(Options);

/// Projects that windows are to open as soon as they are there.
#[derive(Default)]
struct Wanted(Vec<String>);

impl Global for Wanted {}

/// The sessions of all windows.
#[derive(Default)]
struct Sessions(Vec<WeakEntity<Session>>);

impl Global for Sessions {}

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
pub fn run(options: Options) {
    let app = gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed);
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
        let quit = options.quit.clone();
        cx.on_app_quit(move |_| {
            quit();
            async {}
        })
        .detach();
        cx.set_global(Wanted(options.project.clone().into_iter().collect()));
        cx.set_global(Start(options));
        cx.set_global(Sessions::default());
        menus::install(cx);
        open_window(cx);
        #[cfg(feature = "driver")]
        if let Some(socket) = driver {
            crate::driver::listen(&socket, cx);
        }
    });
}

fn window_options(is_driven: bool, wanted: (f32, f32), cx: &App) -> WindowOptions {
    let bounds = match is_driven {
        true => Bounds::new(point(px(0.0), px(40.0)), size(px(wanted.0), px(wanted.1))),
        false => Bounds::centered(None, size(px(wanted.0), px(wanted.1)), cx),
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
    let start = cx.global::<Start>();
    let (is_driven, wanted) = (start.is_driven(), start.0.size);
    let outside = (start.0.connect)();
    let project = cx.global_mut::<Wanted>().0.pop();
    let options = window_options(is_driven, wanted, cx);
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        let view = view_of(window).expect("a window of macOS has a view");
        let host = outside.host.clone();
        let shell = cx.new(|cx| Shell::new(outside, view, window, cx));
        let session = shell.read(cx).models.session.downgrade();
        cx.global_mut::<Sessions>().0.push(session);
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
    cx.spawn(async move |_| {
        if let Err(error) = opened.await {
            eprintln!("The window did not open: {error}");
        }
    })
    .detach();
}

/// Opens a project in a window of its own.
pub fn open_in_new_window(dir: String, cx: &mut App) {
    cx.global_mut::<Wanted>().0.push(dir);
    open_window(cx);
}

/// Whether a window has the project in this folder open.
pub fn is_open_somewhere(dir: &str, cx: &App) -> bool {
    let sessions = cx.global::<Sessions>().0.iter();
    let mut open = sessions.filter_map(|session| session.upgrade());
    open.any(|session| {
        let session = session.read(cx);
        let is_open = session.open().is_some_and(|open| open.snapshot.dir == dir);
        is_open || session.is_opening(dir)
    })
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
