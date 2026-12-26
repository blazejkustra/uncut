//! The Mac's windows as the interface needs them: a frame drawn on demand, the playhead's layer,
//! and for the test driver real events and the tree VoiceOver reads.

mod access;
mod hands;
mod layers;

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEventType, NSScreen, NSView};

pub use access::AccessNode;
pub use hands::{Hands, MouseKind};
pub use layers::{Line, PictureView};

/// GPUI's view in an open window. Main thread only.
#[derive(Clone)]
pub struct GpuiView(Retained<NSView>);

impl GpuiView {
    /// # Safety
    /// `view` is the `NSView` of an open window, and this runs on the main thread.
    pub unsafe fn new(view: NonNull<c_void>) -> Option<Self> {
        // SAFETY: the caller passes a live view, and retaining it keeps it alive.
        unsafe { Retained::retain(view.as_ptr().cast::<NSView>()) }.map(Self)
    }

    /// Runs GPUI's own frame callback. macOS calls it from a display link, which gives no ticks
    /// while the display sleeps or the window is hidden.
    pub fn draw_now(&self) {
        // SAFETY: `displayLayer:` is the delegate method of a layer-backed view, with its layer.
        unsafe {
            let layer: Option<Retained<AnyObject>> = msg_send![&*self.0, layer];
            let _: () = msg_send![&*self.0, displayLayer: layer.as_deref()];
        }
    }

    pub fn bring_forward_without_focus(&self) {
        if let Some(window) = self.0.window() {
            window.orderFrontRegardless();
        }
    }

    pub fn resize(&self, width: f64, height: f64) {
        if let Some(window) = self.0.window() {
            let mut frame = window.frame();
            frame.size.width = width;
            frame.size.height = height;
            window.setFrame_display(frame, true);
        }
    }

    /// The pixels per point of the window.
    pub fn scale(&self) -> f64 {
        self.0
            .window()
            .map_or(1.0, |window| window.backingScaleFactor())
    }
}

/// The physical key of the key event being handled, as macOS numbers them.
pub fn current_key_code() -> Option<u16> {
    let main = MainThreadMarker::new()?;
    let event = NSApplication::sharedApplication(main).currentEvent()?;
    let is_key = matches!(event.r#type(), NSEventType::KeyDown | NSEventType::KeyUp);
    is_key.then(|| event.keyCode())
}

/// Keeps the app out of the Dock and never takes the focus. For runs by agents.
pub fn stay_in_background() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

/// Whether a display is attached and awake.
pub fn screen_is_on() -> bool {
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    let display = objc2_core_graphics::CGMainDisplayID();
    NSScreen::mainScreen(main).is_some() && !objc2_core_graphics::CGDisplayIsAsleep(display)
}
