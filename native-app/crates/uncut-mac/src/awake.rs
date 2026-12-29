use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

/// The Mac doesn't go to sleep by itself, and doesn't slow this process down, while one of these is
/// kept.
pub struct KeepAwake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: a token that nobody changes. NSProcessInfo takes it back on any thread.
unsafe impl Send for KeepAwake {}
// SAFETY: as above.
unsafe impl Sync for KeepAwake {}

impl KeepAwake {
    /// `reason` shows in the system's own tools.
    pub fn new(reason: &str) -> Self {
        Self::begin(NSActivityOptions::UserInitiated, reason)
    }

    /// The display stays on too.
    pub fn with_display(reason: &str) -> Self {
        let display = NSActivityOptions::IdleDisplaySleepDisabled;
        Self::begin(NSActivityOptions::UserInitiated | display, reason)
    }

    fn begin(options: NSActivityOptions, reason: &str) -> Self {
        let reason = NSString::from_str(reason);
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason))
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        // SAFETY: it is the token of an activity that hasn't ended.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}
