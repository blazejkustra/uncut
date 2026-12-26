//! The viewer in a window of the Mac: a layer of its own beneath GPUI's drawing, that the player's
//! render thread fills at the display's pace, and the playhead's line above it.

mod pacer;
mod presenter;
mod view;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use uncut_core::clip_box::Rect;
use uncut_engine::{EngineError, Pacer, Player, Playhead, ViewerView, WindowHost, WindowView};

use crate::window::{GpuiView, Line};

pub use pacer::{Paced, keep_time};
pub use presenter::{LayerDrawable, LayerPresenter};
pub use view::VideoView;

/// Main thread only.
pub fn window_host() -> Rc<dyn WindowHost> {
    Rc::new(MacHost)
}

struct MacHost;

struct Viewer(VideoView);

impl ViewerView for Viewer {
    fn native_view(&self) -> NonNull<c_void> {
        self.0.as_ptr()
    }
}

struct PlayheadLine(Line);

impl Playhead for PlayheadLine {
    fn place(&self, line: Option<Rect>) {
        self.0.place(line.map(|Rect { x, y, w, h }| [x, y, w, h]));
    }
}

impl WindowHost for MacHost {
    fn open_viewer(
        &self,
        window: WindowView,
        player: &Player,
    ) -> Result<Box<dyn ViewerView>, EngineError> {
        let view = VideoView::open(gpui_view(window)?.scale())?;
        let pacer: Box<dyn Pacer> = view.display_pacer();
        view.attach(player, pacer);
        Ok(Box::new(Viewer(view)))
    }

    fn open_playhead(
        &self,
        window: WindowView,
        colour: [f32; 4],
    ) -> Result<Arc<dyn Playhead>, EngineError> {
        let line = Line::open(&gpui_view(window)?, colour.map(f64::from));
        let line = line.ok_or_else(|| refused("The window has no layer for the playhead."))?;
        Ok(Arc::new(PlayheadLine(line)))
    }

    fn draw_now(&self, window: WindowView) {
        if let Ok(view) = gpui_view(window) {
            view.draw_now();
        }
    }
}

fn gpui_view(window: WindowView) -> Result<GpuiView, EngineError> {
    // SAFETY: a `WindowView` belongs to an open window, and the interface calls from the main thread.
    let view = unsafe { GpuiView::new(window.as_ptr()) };
    view.ok_or_else(|| refused("The window has no view."))
}

fn refused(why: &str) -> EngineError {
    EngineError::Refused(why.to_owned())
}
