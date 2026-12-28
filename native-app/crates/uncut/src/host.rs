//! The Mac's windows, as the interface asks for them.

use std::cell::Cell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use uncut_engine::{Player, timer_pacer};
use uncut_mac::viewer::{Paced, VideoView};
use uncut_mac::window::{
    self, GpuiView, PictureSurface, PictureView, current_key_code, screen_is_on,
};
use uncut_media::trouble;
use uncut_ui::host::{
    Corner, EngineError, LinkDrag, Playhead, TellLink, ViewerView, WindowHost, WindowView,
};

/// Where the pictures of a window go, once its viewer is open.
#[derive(Clone, Default)]
pub struct Screen(Arc<Mutex<Option<PictureSurface>>>);

impl Screen {
    fn set(&self, surface: Option<PictureSurface>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = surface;
    }

    /// RGBA, row by row without padding.
    pub fn show(&self, width: usize, height: usize, pixels: &[u8]) {
        let surface = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(surface) = &*surface {
            surface.show(width, height, pixels);
        }
    }
}

/// Another folder in place of the Bin, for tests.
fn move_into(folder: &Path, bin: &Path) -> Result<PathBuf, String> {
    let name = folder.file_name().ok_or("It has no name.")?;
    let there = bin.join(name);
    std::fs::rename(folder, &there).map_err(|error| trouble::sentence(&error))?;
    Ok(there)
}

struct Viewer {
    view: PictureView,
    screen: Screen,
}

impl ViewerView for Viewer {
    fn native_view(&self) -> NonNull<c_void> {
        self.view.as_ptr()
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.screen.set(None);
    }
}

/// A view for a player that draws its own pictures.
pub fn open_screen(screen: &Screen) -> Result<Box<dyn ViewerView>, EngineError> {
    let refused = || EngineError::Refused("The viewer needs the main thread.".to_string());
    let view = PictureView::new().ok_or_else(refused)?;
    screen.set(view.surface());
    Ok(Box::new(Viewer {
        view,
        screen: screen.clone(),
    }))
}

struct DarkViewer(VideoView);

impl ViewerView for DarkViewer {
    fn native_view(&self) -> NonNull<c_void> {
        self.0.as_ptr()
    }
}

/// The engine's part of a window, and what only the interface asks for.
pub struct MacHost {
    engine: Rc<dyn uncut_engine::WindowHost>,
    /// A driven app plays on while the display is off, by a clock of its own.
    plays_in_the_dark: bool,
}

impl MacHost {
    pub fn new(is_driven: bool) -> Self {
        Self {
            engine: uncut_mac::window_host(),
            plays_in_the_dark: is_driven && !screen_is_on(),
        }
    }
}

fn gpui_view(window: WindowView) -> Option<GpuiView> {
    // SAFETY: a `WindowView` belongs to an open window, and the interface runs on the main thread.
    unsafe { GpuiView::new(window.as_ptr()) }
}

impl uncut_engine::WindowHost for MacHost {
    fn open_viewer(
        &self,
        window: WindowView,
        player: &Player,
    ) -> Result<Box<dyn ViewerView>, EngineError> {
        if !self.plays_in_the_dark {
            return self.engine.open_viewer(window, player);
        }
        let scale = gpui_view(window).map_or(2.0, |view| view.scale());
        let view = VideoView::open(scale)?;
        view.attach_in_the_dark(player, Box::new(Paced(timer_pacer(60.0))));
        Ok(Box::new(DarkViewer(view)))
    }

    fn open_playhead(
        &self,
        window: WindowView,
        colour: [f32; 4],
    ) -> Result<Arc<dyn Playhead>, EngineError> {
        self.engine.open_playhead(window, colour)
    }

    fn draw_now(&self, window: WindowView) {
        self.engine.draw_now(window);
    }
}

impl WindowHost for MacHost {
    fn key_code(&self) -> Option<u16> {
        current_key_code()
    }

    fn set_least_size(&self, window: WindowView, (width, height): (f64, f64)) {
        if let Some(view) = gpui_view(window) {
            view.set_least_size(width, height);
        }
    }

    fn set_size(&self, window: WindowView, (width, height): (f64, f64)) {
        if let Some(view) = gpui_view(window) {
            view.fit(width, height);
        }
    }

    fn corner(&self, window: WindowView) -> Option<Corner> {
        gpui_view(window)?.corner()
    }

    fn stand(&self, window: WindowView, (width, height): (f64, f64), corner: Option<Corner>) {
        if let Some(view) = gpui_view(window) {
            view.stand(width, height, corner);
        }
    }

    fn leaves_full_screen(&self, window: WindowView) -> Option<Rc<Cell<bool>>> {
        let view = gpui_view(window)?;
        view.is_full_screen().then(|| view.listen_for_exit())
    }

    fn show_without_focus(&self, window: WindowView) {
        if let Some(view) = gpui_view(window) {
            view.bring_forward_without_focus();
        }
    }

    fn take_links(&self, window: WindowView, tell: TellLink) {
        if let Some(view) = gpui_view(window) {
            view.take_links(Box::new(move |drag| {
                tell(match drag {
                    window::LinkDrag::Entered { link, at } => LinkDrag::Entered { link, at },
                    window::LinkDrag::Moved { at } => LinkDrag::Moved { at },
                    window::LinkDrag::Dropped { at } => LinkDrag::Dropped { at },
                    window::LinkDrag::Left => LinkDrag::Left,
                })
            }));
        }
    }

    fn close(&self, window: WindowView) {
        if let Some(view) = gpui_view(window) {
            view.close();
        }
    }

    fn window_number(&self, window: WindowView) -> Option<u32> {
        gpui_view(window)?.number()
    }

    fn set_dock_progress(&self, part: Option<f64>) {
        uncut_mac::set_dock_progress(part);
    }

    fn listen_for_quit(&self, tell: Box<dyn Fn()>) {
        uncut_mac::listen_for_quit(tell);
    }

    fn answer_quit(&self, may_quit: bool) -> bool {
        uncut_mac::answer_quit(may_quit)
    }

    fn listen_for_reduced_motion(&self, tell: Box<dyn Fn(bool)>) {
        uncut_mac::listen_for_reduced_motion(tell);
    }

    fn move_to_bin(&self, folder: &Path) -> Result<PathBuf, String> {
        match std::env::var_os("UNCUT_BIN") {
            Some(bin) => move_into(folder, Path::new(&bin)),
            None => uncut_mac::move_to_bin(folder),
        }
    }

    fn system_version(&self) -> Option<String> {
        Some(uncut_mac::window::system_version())
    }

    #[cfg(feature = "driver")]
    fn hands(&self, window: WindowView) -> Box<dyn uncut_ui::driver::Hands> {
        let view = gpui_view(window).expect("a driven window has a view");
        Box::new(crate::hands::MacHands::new(view))
    }
}
