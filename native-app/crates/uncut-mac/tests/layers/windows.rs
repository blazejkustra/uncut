//! Windows made here.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub fn open_window(main: MainThreadMarker, (width, height): (f64, f64)) -> Retained<NSWindow> {
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(width, height));
    // SAFETY: a window made here, and not released when it closes.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    let content = window.contentView().expect("a view");
    content.setWantsLayer(true);
    window
}
