//! The Mac's windows, as the interface sees them.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

use uncut_core::clip_box::Rect;

use crate::{EngineError, Player};

/// `uncut-ui` can't depend on `uncut-mac`, so the app passes this in. Main thread only.
pub trait WindowHost {
    /// Makes a view, attaches the player to it and follows its window's scale. Any other viewer lets
    /// go.
    fn open_viewer(
        &self,
        window: WindowView,
        player: &Player,
    ) -> Result<Box<dyn ViewerView>, EngineError>;
    /// A line above everything GPUI draws in that window.
    fn open_playhead(
        &self,
        window: WindowView,
        colour: [f32; 4],
    ) -> Result<Arc<dyn Playhead>, EngineError>;
    /// Runs GPUI's frame in the current transaction. For panel dividers, and for the driver on a
    /// locked or sleeping Mac.
    fn draw_now(&self, window: WindowView);
}

/// Dropping it detaches the player. Drop GPUI's `NativeView` first.
pub trait ViewerView {
    /// The `NSView` for `gpui::NativeView::new`.
    fn native_view(&self) -> NonNull<c_void>;
}

/// GPUI's `NSView`, from its window's `raw-window-handle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowView(NonNull<c_void>);

impl WindowView {
    /// # Safety
    /// `view` is the content view of a window that is open for as long as this value is used.
    pub unsafe fn new(view: NonNull<c_void>) -> Self {
        Self(view)
    }

    pub fn as_ptr(self) -> NonNull<c_void> {
        self.0
    }
}

/// The line over the timeline, with its handle. The render thread moves it together with the
/// picture.
#[derive(Clone)]
pub struct PlayheadTrack {
    pub layer: Arc<dyn Playhead>,
    /// Window points at frame 0, and points per frame.
    pub origin: f64,
    pub per_frame: f64,
    /// Where it may show, in window points. Shortened or empty under a menu.
    pub clip: Rect,
}

pub trait Playhead: Send + Sync {
    /// `None` hides it. Without animation, from any thread.
    fn place(&self, line: Option<Rect>);
}
