//! The Mac's windows, as the interface asks for them.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};

use uncut_mac::window::{GpuiView, Line, PictureSurface, PictureView, current_key_code};
use uncut_ui::host::{Playhead, Rect, ViewerView, WindowHost, WindowView};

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

pub struct MacHost {
    screen: Screen,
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

struct Layer(Line);

impl Playhead for Layer {
    fn place(&self, line: Option<Rect>) {
        self.0.place(line.map(|Rect { x, y, w, h }| [x, y, w, h]));
    }
}

fn gpui_view(window: WindowView) -> Option<GpuiView> {
    // SAFETY: a `WindowView` belongs to an open window, and the interface runs on the main thread.
    unsafe { GpuiView::new(window.as_ptr()) }
}

impl MacHost {
    pub fn new(screen: Screen) -> Self {
        Self { screen }
    }
}

impl WindowHost for MacHost {
    fn open_viewer(&self, _: WindowView) -> Result<Box<dyn ViewerView>, String> {
        let view = PictureView::new().ok_or("The viewer needs the main thread.")?;
        self.screen.set(view.surface());
        Ok(Box::new(Viewer {
            view,
            screen: self.screen.clone(),
        }))
    }

    fn open_playhead(
        &self,
        window: WindowView,
        colour: [f32; 4],
    ) -> Result<Arc<dyn Playhead>, String> {
        let view = gpui_view(window).ok_or("The window has no view.")?;
        let line = Line::open(&view, colour.map(f64::from)).ok_or("The view has no layer.")?;
        Ok(Arc::new(Layer(line)))
    }

    fn draw_now(&self, window: WindowView) {
        if let Some(view) = gpui_view(window) {
            view.draw_now();
        }
    }

    fn key_code(&self) -> Option<u16> {
        current_key_code()
    }

    fn set_least_size(&self, window: WindowView, (width, height): (f64, f64)) {
        if let Some(view) = gpui_view(window) {
            view.set_least_size(width, height);
        }
    }

    fn show_without_focus(&self, window: WindowView) {
        if let Some(view) = gpui_view(window) {
            view.bring_forward_without_focus();
        }
    }

    #[cfg(feature = "driver")]
    fn hands(&self, window: WindowView) -> Box<dyn uncut_ui::driver::Hands> {
        let view = gpui_view(window).expect("a driven window has a view");
        Box::new(crate::hands::MacHands(view))
    }
}
