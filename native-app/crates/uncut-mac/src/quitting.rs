//! Quitting from the Dock, by logging out or by shutting down. The app is asked before.

use std::cell::{Cell, OnceCell};

use dispatch2::DispatchQueue;
use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::NSAppleEventManager;

type Answer = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> NSApplicationTerminateReply;

thread_local! {
    static TELL: OnceCell<Box<dyn Fn()>> = const { OnceCell::new() };
    /// macOS waits for `answer_quit`.
    static IS_ASKED: Cell<bool> = const { Cell::new(false) };
}

/// `tell` hears when somebody outside of the app wants it to quit, and `answer_quit` has to follow.
/// The app's delegate must be there already.
pub fn listen_for_quit(tell: Box<dyn Fn()>) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    let Some(delegate) = app.delegate() else {
        return;
    };
    TELL.with(|kept| kept.set(tell).ok());
    let delegate: &AnyObject = (*delegate).as_ref();
    let class = std::ptr::from_ref(delegate.class()).cast_mut();
    // SAFETY: the function takes and returns what the protocol says of this method, and every
    // function pointer can be kept as an `Imp`.
    unsafe {
        let answer = std::mem::transmute::<Answer, Imp>(should_terminate);
        let types = c"Q@:@".as_ptr();
        class_addMethod(class, sel!(applicationShouldTerminate:), answer, types);
    }
}

extern "C-unwind" fn should_terminate(
    _: &AnyObject,
    _: Sel,
    _: *mut AnyObject,
) -> NSApplicationTerminateReply {
    // The app itself quits without an event, after it has asked.
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent();
    if event.is_none() {
        return NSApplicationTerminateReply::TerminateNow;
    }
    if IS_ASKED.replace(true) {
        return NSApplicationTerminateReply::TerminateCancel;
    }
    TELL.with(|kept| {
        if let Some(tell) = kept.get() {
            tell();
        }
    });
    NSApplicationTerminateReply::TerminateLater
}

/// False when nobody outside of the app waits for it.
pub fn answer_quit(may_quit: bool) -> bool {
    let is_asked = IS_ASKED.replace(false);
    if is_asked {
        // The app may be in the middle of a change, and quitting closes its windows.
        DispatchQueue::main().exec_async(move || {
            if let Some(main) = MainThreadMarker::new() {
                NSApplication::sharedApplication(main).replyToApplicationShouldTerminate(may_quit);
            }
        });
    }
    is_asked
}
