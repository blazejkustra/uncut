//! The Mac's windows as the interface needs them: a frame drawn on demand, the playhead's layer,
//! and for the test driver real events and the tree VoiceOver reads.

mod access;
mod composed;
mod full_screen;
mod hands;
mod layers;
mod links;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEventType, NSScreen, NSView, NSWindow,
};
use objc2_foundation::{NSPoint, NSProcessInfo, NSRect, NSSize, NSUserDefaults, ns_string};

pub use access::AccessNode;
pub use composed::{Composed, Composer};
pub use hands::{Hands, MouseKind};
pub use layers::{Line, PictureSurface, PictureView};
pub use links::{LinkDrag, TellLink};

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

    /// What the screen would show of the window.
    pub fn composed(&self, composer: &Composer) -> Option<Composed> {
        composer.compose(&*self.0.window()?, self.scale())
    }

    pub fn bring_forward_without_focus(&self) {
        if let Some(window) = self.0.window() {
            window.orderFrontRegardless();
        }
    }

    /// As the red button does: the window is asked first.
    pub fn close(&self) {
        if let Some(window) = self.0.window() {
            window.performClose(None);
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

    /// Keeps the upper left corner where it can, and the window on its screen.
    pub fn fit(&self, width: f64, height: f64) {
        let Some(window) = self.0.window() else {
            return;
        };
        place(
            &window,
            corner_of(window.frame()),
            NSSize::new(width, height),
        );
    }

    /// The upper left corner, as macOS counts: up from the bottom of the first screen.
    pub fn corner(&self) -> Option<(f64, f64)> {
        let corner = corner_of(self.0.window()?.frame());
        Some((corner.x, corner.y))
    }

    /// With this corner when that is on the window's screen, else in the middle.
    pub fn stand(&self, width: f64, height: f64, corner: Option<(f64, f64)>) {
        let Some(window) = self.0.window() else {
            return;
        };
        let size = NSSize::new(width, height);
        let Some(room) = window.screen().map(|screen| screen.visibleFrame()) else {
            place(&window, corner_of(window.frame()), size);
            return;
        };
        let corner = corner.map(|(x, y)| NSPoint::new(x, y));
        let corner = corner.filter(|corner| has(room, *corner));
        let middle = NSPoint::new(
            room.origin.x + (room.size.width - width) / 2.0,
            room.origin.y + (room.size.height + height) / 2.0,
        );
        place(&window, corner.unwrap_or(middle), size);
    }

    /// The window can't get smaller, and grows if it is.
    pub fn set_least_size(&self, width: f64, height: f64) {
        let Some(window) = self.0.window() else {
            return;
        };
        window.setContentMinSize(NSSize::new(width, height));
        let mut frame = window.frame();
        let is_small = frame.size.width < width || frame.size.height < height;
        if is_small {
            frame.size.width = frame.size.width.max(width);
            frame.size.height = frame.size.height.max(height);
            window.setFrame_display(frame, true);
        }
    }

    /// Hears of the links that are dragged over the window from now on.
    pub fn take_links(&self, tell: TellLink) {
        if let Some(main) = MainThreadMarker::new() {
            links::catch(&self.0, main, tell);
        }
    }

    /// What macOS calls the window.
    pub fn number(&self) -> Option<u32> {
        let number = self.0.window()?.windowNumber();
        u32::try_from(number).ok().filter(|number| *number > 0)
    }

    /// The pixels per point of the window.
    pub fn scale(&self) -> f64 {
        self.0
            .window()
            .map_or(1.0, |window| window.backingScaleFactor())
    }
}

fn corner_of(frame: NSRect) -> NSPoint {
    NSPoint::new(frame.origin.x, frame.origin.y + frame.size.height)
}

fn has(room: NSRect, corner: NSPoint) -> bool {
    let (right, top) = (
        room.origin.x + room.size.width,
        room.origin.y + room.size.height,
    );
    (room.origin.x..right).contains(&corner.x) && corner.y > room.origin.y && corner.y <= top
}

/// Moves and shrinks it as far as its screen needs.
fn place(window: &NSWindow, corner: NSPoint, size: NSSize) {
    let mut size = size;
    let mut origin = NSPoint::new(corner.x, corner.y - size.height);
    if let Some(screen) = window.screen() {
        let room = screen.visibleFrame();
        size.width = size.width.min(room.size.width);
        size.height = size.height.min(room.size.height);
        let most = NSPoint::new(
            room.origin.x + room.size.width - size.width,
            room.origin.y + room.size.height - size.height,
        );
        origin.x = corner.x.clamp(room.origin.x, most.x);
        origin.y = (corner.y - size.height).clamp(room.origin.y, most.y);
    }
    window.setFrame_display(NSRect::new(origin, size), true);
}

/// The physical key of the key event being handled, as macOS numbers them.
pub fn current_key_code() -> Option<u16> {
    let main = MainThreadMarker::new()?;
    let event = NSApplication::sharedApplication(main).currentEvent()?;
    let is_key = matches!(event.r#type(), NSEventType::KeyDown | NSEventType::KeyUp);
    is_key.then(|| event.keyCode())
}

/// macOS thickens light text on a dark ground, which makes every weight look one step bolder.
/// Before the first text is drawn.
pub fn draw_text_as_designed() {
    let key = ns_string!("AppleFontSmoothing");
    NSUserDefaults::standardUserDefaults().setInteger_forKey(0, key);
}

/// Keeps the app out of the Dock and never takes the focus. For runs by agents.
pub fn stay_in_background() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

/// The processor time this process has used.
pub fn processor_time() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the call fills the value it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &raw mut time) };
    Duration::new(
        time.tv_sec.unsigned_abs(),
        time.tv_nsec.unsigned_abs() as u32,
    )
}

/// Of macOS, as "27.2".
pub fn system_version() -> String {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    format!("{}.{}", version.majorVersion, version.minorVersion)
}

/// Whether a display is attached and awake.
pub fn screen_is_on() -> bool {
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    let display = objc2_core_graphics::CGMainDisplayID();
    NSScreen::mainScreen(main).is_some() && !objc2_core_graphics::CGDisplayIsAsleep(display)
}
