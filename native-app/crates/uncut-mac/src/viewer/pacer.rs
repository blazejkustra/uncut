//! The render thread's rhythm: the display link of the screen the viewer is on.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::NSObject;
use objc2::{AnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_app_kit::NSView;
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, kCFRunLoopDefaultMode,
};
use objc2_foundation::{NSDefaultRunLoopMode, NSRunLoop};
use objc2_quartz_core::CADisplayLink;
use uncut_audio::HostTime;
use uncut_engine::{Pacer, Tick};

/// Seconds. The thread sleeps until a tick or a call, so this only has to be long.
const FOR_EVER: f64 = 1e9;

pub(super) struct DisplayPacer {
    link: Retained<CADisplayLink>,
    bell: Arc<Bell>,
    /// Set by the link's callback, which runs on this thread.
    due: Due,
}

#[derive(Clone, Default)]
struct Due(Rc<Cell<Option<HostTime>>>);

// SAFETY: Core Animation lets a display link be used off the main thread. The cell is shared with the
// link's target only, whose method runs on the thread whose run loop the link is in: this pacer's.
unsafe impl Send for DisplayPacer {}

impl DisplayPacer {
    /// Main thread only, since the link belongs to a view.
    pub fn new(view: &NSView) -> Self {
        let due = Due::default();
        let target = LinkTarget::new(due.clone());
        // SAFETY: the target answers the selector, and the link keeps it alive.
        let link = unsafe { view.displayLinkWithTarget_selector(&target, sel!(tick:)) };
        link.setPaused(true);
        Self {
            link,
            bell: Bell::new(),
            due,
        }
    }
}

impl Pacer for DisplayPacer {
    fn enter(&mut self) {
        keep_time();
        // SAFETY: a constant string of the framework, and the run loop of this thread.
        unsafe {
            let mode = NSDefaultRunLoopMode;
            self.link
                .addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), mode);
        }
        self.bell.listen_here();
    }

    fn run(&mut self) {
        if self.link.isPaused() {
            self.link.setPaused(false);
        }
    }

    fn rest(&mut self) {
        if !self.link.isPaused() {
            self.link.setPaused(true);
        }
        self.due.0.set(None);
    }

    fn wait(&mut self) -> Tick {
        loop {
            if let Some(due) = self.due.0.take() {
                return Tick::Draw(due);
            }
            if self.bell.has_rung() {
                return Tick::Woken;
            }
            autoreleasepool(|_| {
                // SAFETY: a constant string of the framework.
                CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, FOR_EVER, true);
            });
        }
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let bell = Arc::clone(&self.bell);
        Arc::new(move || bell.ring())
    }
}

impl Drop for DisplayPacer {
    fn drop(&mut self) {
        self.link.invalidate();
        self.bell.source.invalidate();
    }
}

/// Wakes a thread that waits in its run loop. A signal that comes before it waits isn't lost.
struct Bell {
    has_rung: AtomicBool,
    source: CFRetained<CFRunLoopSource>,
    listener: OnceLock<CFRetained<CFRunLoop>>,
}

// SAFETY: run loops and their sources may be signalled and woken from any thread.
unsafe impl Send for Bell {}
// SAFETY: as above.
unsafe impl Sync for Bell {}

extern "C-unwind" fn do_nothing(_: *mut c_void) {}

impl Bell {
    fn new() -> Arc<Self> {
        let mut context = CFRunLoopSourceContext {
            version: 0,
            info: ptr::null_mut(),
            retain: None,
            release: None,
            copyDescription: None,
            equal: None,
            hash: None,
            schedule: None,
            cancel: None,
            perform: Some(do_nothing),
        };
        // SAFETY: the context is valid for the call, which copies it.
        let source = unsafe { CFRunLoopSource::new(None, 0, &raw mut context) };
        Arc::new(Self {
            has_rung: AtomicBool::new(false),
            source: source.expect("a source without data can always be made"),
            listener: OnceLock::new(),
        })
    }

    fn listen_here(&self) {
        if let Some(here) = CFRunLoop::current() {
            // SAFETY: a constant string of the framework.
            here.add_source(Some(&self.source), unsafe { kCFRunLoopDefaultMode });
            let _ = self.listener.set(here);
        }
    }

    fn ring(&self) {
        self.has_rung.store(true, Ordering::Release);
        self.source.signal();
        if let Some(listener) = self.listener.get() {
            listener.wake_up();
        }
    }

    fn has_rung(&self) -> bool {
        self.has_rung.swap(false, Ordering::Acquire)
    }
}

define_class!(
    // SAFETY: NSObject may be subclassed freely, and the class has no Drop.
    #[unsafe(super(NSObject))]
    #[ivars = Due]
    struct LinkTarget;

    impl LinkTarget {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            let due = HostTime((link.targetTimestamp() * 1e9) as u64);
            self.ivars().0.set(Some(due));
        }
    }
);

impl LinkTarget {
    fn new(due: Due) -> Retained<Self> {
        let this = Self::alloc().set_ivars(due);
        // SAFETY: NSObject's init takes no arguments.
        unsafe { msg_send![super(this), init] }
    }
}

/// Another pacer on a thread with a display link's priority. For measurements while the display
/// sleeps.
pub struct Paced(pub Box<dyn Pacer>);

impl Pacer for Paced {
    fn enter(&mut self) {
        keep_time();
        self.0.enter();
    }

    fn run(&mut self) {
        self.0.run();
    }

    fn rest(&mut self) {
        self.0.rest();
    }

    fn wait(&mut self) -> Tick {
        self.0.wait()
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.0.waker()
    }
}

/// The scheduling class of sound and display link threads for this thread: 4 ms of work within
/// 10 ms, at every refresh.
#[expect(deprecated, reason = "libc points to another crate for these calls")]
pub fn keep_time() {
    const REFRESH: f64 = 1.0 / 60.0;
    let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: the call fills the value it is given.
    unsafe { libc::mach_timebase_info(&raw mut base) };
    let ticks_per_second = 1e9 * f64::from(base.denom.max(1)) / f64::from(base.numer.max(1));
    let ticks = |seconds: f64| (seconds * ticks_per_second) as u32;
    let mut policy = libc::thread_time_constraint_policy_data_t {
        period: ticks(REFRESH),
        computation: ticks(0.004),
        constraint: ticks(0.010),
        preemptible: 1,
    };
    // SAFETY: the policy matches its kind and count. When it is refused the thread keeps the priority
    // it has.
    unsafe {
        libc::thread_policy_set(
            libc::mach_thread_self(),
            libc::THREAD_TIME_CONSTRAINT_POLICY as u32,
            (&raw mut policy).cast(),
            libc::THREAD_TIME_CONSTRAINT_POLICY_COUNT,
        );
    }
}
