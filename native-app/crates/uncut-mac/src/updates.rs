//! New versions of the app, through the Sparkle that the packaged app carries. Sparkle checks,
//! downloads and installs; what the user sees is the app's own.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString};

/// What Sparkle takes for an answer.
const INSTALL: isize = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Checking,
    /// There is no newer one.
    None,
    Downloading {
        version: String,
        part: f64,
    },
    /// It is installed when the app quits, or at once with `Updates::install`.
    Ready {
        version: String,
    },
    /// The app is to quit now, and starts again by itself.
    Restarting,
    Failed(String),
}

pub type Tell = Box<dyn Fn(Update)>;
type Reply = RcBlock<dyn Fn(isize)>;

struct Facts {
    tell: Tell,
    /// Asked for updates here in place of the app's own list.
    feed: Option<Retained<NSString>>,
    version: RefCell<String>,
    expected: Cell<u64>,
    received: Cell<u64>,
    ready: RefCell<Option<Reply>>,
}

impl Facts {
    fn downloading(&self) {
        let expected = self.expected.get().max(1) as f64;
        let part = (self.received.get() as f64 / expected).min(1.0);
        let version = self.version.borrow().clone();
        (self.tell)(Update::Downloading { version, part });
    }
}

define_class!(
    // SAFETY: NSObject may be subclassed, and the class has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Facts]
    struct Driver;

    // SAFETY: the protocol asks for nothing more.
    unsafe impl NSObjectProtocol for Driver {}

    // SAFETY: the methods have the signatures of Sparkle's SPUUserDriver and SPUUpdaterDelegate.
    impl Driver {
        #[unsafe(method(showUpdatePermissionRequest:reply:))]
        fn asks_for_permission(&self, _: &AnyObject, _: &AnyObject) {}

        #[unsafe(method(showUserInitiatedUpdateCheckWithCancellation:))]
        fn is_checking(&self, _: &AnyObject) {
            (self.ivars().tell)(Update::Checking);
        }

        #[unsafe(method(showUpdateFoundWithAppcastItem:state:reply:))]
        fn found(&self, item: &AnyObject, _: &AnyObject, reply: &DynBlock<dyn Fn(isize)>) {
            // SAFETY: an SUAppcastItem has this property.
            let version: Retained<NSString> = unsafe { msg_send![item, displayVersionString] };
            let facts = self.ivars();
            *facts.version.borrow_mut() = version.to_string();
            facts.received.set(0);
            facts.expected.set(0);
            facts.downloading();
            reply.call((INSTALL,));
        }

        #[unsafe(method(showUpdateReleaseNotesWithDownloadData:))]
        fn has_notes(&self, _: &AnyObject) {}

        #[unsafe(method(showUpdateReleaseNotesFailedToDownloadWithError:))]
        fn has_no_notes(&self, _: &NSError) {}

        #[unsafe(method(showUpdateNotFoundWithError:acknowledgement:))]
        fn found_none(&self, _: &NSError, seen: &DynBlock<dyn Fn()>) {
            (self.ivars().tell)(Update::None);
            seen.call(());
        }

        #[unsafe(method(showUpdaterError:acknowledgement:))]
        fn failed(&self, error: &NSError, seen: &DynBlock<dyn Fn()>) {
            self.ivars().ready.take();
            (self.ivars().tell)(Update::Failed(error.localizedDescription().to_string()));
            seen.call(());
        }

        #[unsafe(method(showDownloadInitiatedWithCancellation:))]
        fn download_begins(&self, _: &AnyObject) {}

        #[unsafe(method(showDownloadDidReceiveExpectedContentLength:))]
        fn expects(&self, bytes: u64) {
            self.ivars().expected.set(bytes);
        }

        #[unsafe(method(showDownloadDidReceiveDataOfLength:))]
        fn received(&self, bytes: u64) {
            let facts = self.ivars();
            facts.received.set(facts.received.get() + bytes);
            facts.downloading();
        }

        #[unsafe(method(showDownloadDidStartExtractingUpdate))]
        fn unpacks(&self) {}

        #[unsafe(method(showExtractionReceivedProgress:))]
        fn has_unpacked(&self, _: f64) {}

        #[unsafe(method(showReadyToInstallAndRelaunch:))]
        fn is_ready(&self, reply: &DynBlock<dyn Fn(isize)>) {
            let facts = self.ivars();
            *facts.ready.borrow_mut() = Some(reply.copy());
            let version = facts.version.borrow().clone();
            (facts.tell)(Update::Ready { version });
        }

        #[unsafe(method(showInstallingUpdateWithApplicationTerminated:retryTerminatingApplication:))]
        fn installs(&self, _: Bool, _: &AnyObject) {
            (self.ivars().tell)(Update::Restarting);
        }

        #[unsafe(method(showUpdateInstalledAndRelaunched:acknowledgement:))]
        fn is_installed(&self, _: Bool, seen: &DynBlock<dyn Fn()>) {
            seen.call(());
        }

        #[unsafe(method(dismissUpdateInstallation))]
        fn is_over(&self) {
            self.ivars().ready.take();
        }

        #[unsafe(method_id(feedURLStringForUpdater:))]
        fn feed(&self, _: &AnyObject) -> Option<Retained<NSString>> {
            self.ivars().feed.clone()
        }
    }
);

/// Main thread only.
pub struct Updates {
    updater: Retained<AnyObject>,
    driver: Retained<Driver>,
}

fn sparkle() -> Option<&'static AnyClass> {
    let program = std::env::current_exe().ok()?;
    let frameworks: PathBuf = program.parent()?.parent()?.join("Frameworks");
    let path = NSString::from_str(&frameworks.join("Sparkle.framework").to_string_lossy());
    let bundle = NSBundle::bundleWithPath(&path)?;
    // SAFETY: the framework comes with the app, and its signature is the app's.
    unsafe { bundle.load() }.then_some(())?;
    AnyClass::get(c"SPUUpdater")
}

impl Updates {
    /// None for an app without Sparkle or without a list of its releases.
    pub fn start(feed: Option<&str>, tell: Tell) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let bundle = NSBundle::mainBundle();
        let named = |name: &str| bundle.objectForInfoDictionaryKey(&NSString::from_str(name));
        named("SUPublicEDKey")?;
        if feed.is_none() {
            named("SUFeedURL")?;
        }
        let class = sparkle()?;
        let driver = Driver::alloc(main).set_ivars(Facts {
            tell,
            feed: feed.map(NSString::from_str),
            version: RefCell::default(),
            expected: Cell::default(),
            received: Cell::default(),
            ready: RefCell::default(),
        });
        // SAFETY: the initialiser of NSObject.
        let driver: Retained<Driver> = unsafe { msg_send![super(driver), init] };
        // SAFETY: the initialiser of SPUUpdater. The driver answers what both its roles are asked, and
        // `Self` keeps it: the updater doesn't own its delegate.
        let updater: Option<Retained<AnyObject>> = unsafe {
            let new: Allocated<AnyObject> = msg_send![class, alloc];
            msg_send![new, initWithHostBundle: &*bundle, applicationBundle: &*bundle,
                userDriver: &*driver, delegate: &*driver]
        };
        let updater = updater?;
        // SAFETY: the method takes a place for an error, and none is allowed.
        let has_started: Bool =
            unsafe { msg_send![&updater, startUpdater: std::ptr::null_mut::<*mut NSError>()] };
        has_started.as_bool().then_some(Self { updater, driver })
    }

    /// Looks for a newer version and downloads it.
    pub fn check(&self) {
        // SAFETY: a method of SPUUpdater without arguments, on the main thread.
        unsafe { msg_send![&self.updater, checkForUpdates] }
    }

    /// Quits the app, installs what is ready and starts it again.
    pub fn install(&self) -> bool {
        let ready = self.driver.ivars().ready.take();
        let is_ready = ready.is_some();
        if let Some(reply) = ready {
            reply.call((INSTALL,));
        }
        is_ready
    }
}
