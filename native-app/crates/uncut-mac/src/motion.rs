//! "Reduce motion" of the system's accessibility settings.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification as CHANGED,
};
use objc2_foundation::{NSNotification, NSOperationQueue};

/// `tell` hears whether it is on: now, and on the main thread whenever it changes, for the life of
/// the app.
pub fn listen_for_reduced_motion(tell: Box<dyn Fn(bool)>) {
    let workspace = NSWorkspace::sharedWorkspace();
    tell(workspace.accessibilityDisplayShouldReduceMotion());
    let told = RcBlock::new(move |_: NonNull<NSNotification>| {
        tell(NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion());
    });
    let center = workspace.notificationCenter();
    let main = NSOperationQueue::mainQueue();
    // SAFETY: the block runs on the main queue only, so it needs no `Send`. The centre keeps it.
    unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(CHANGED), None, Some(&main), &told);
    }
}
