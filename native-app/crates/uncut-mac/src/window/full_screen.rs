//! The way out of the full screen takes a second, and macOS sets the window's old size at its end.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{NSWindowDidExitFullScreenNotification as OUT, NSWindowStyleMask};
use objc2_foundation::{NSNotification, NSNotificationCenter};

use super::GpuiView;

type Listening = Retained<ProtocolObject<dyn NSObjectProtocol>>;

impl GpuiView {
    pub fn is_full_screen(&self) -> bool {
        let window = self.0.window();
        window.is_some_and(|window| window.styleMask().contains(NSWindowStyleMask::FullScreen))
    }

    /// Turns true once the window has its own place on the screen again, however it gets there.
    pub fn listen_for_exit(&self) -> Rc<Cell<bool>> {
        let is_out = Rc::new(Cell::new(false));
        let Some(window) = self.0.window() else {
            return is_out;
        };
        let listening: Rc<RefCell<Option<Listening>>> = Rc::default();
        let (told, heard) = (is_out.clone(), listening.clone());
        let tell = RcBlock::new(move |_: NonNull<NSNotification>| {
            told.set(true);
            if let Some(listening) = heard.borrow_mut().take() {
                let listening: &AnyObject = listening.as_ref();
                // SAFETY: it is what the centre gave for this block.
                unsafe { NSNotificationCenter::defaultCenter().removeObserver(listening) };
            }
        });
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: windows post it on the main thread, where the block then runs, so it needs no
        // `Send`. The centre keeps it.
        let token = unsafe {
            let window: &AnyObject = window.as_ref();
            center.addObserverForName_object_queue_usingBlock(Some(OUT), Some(window), None, &tell)
        };
        *listening.borrow_mut() = Some(token);
        is_out
    }
}
