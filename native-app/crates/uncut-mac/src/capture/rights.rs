use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_app_kit::NSWorkspace;
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSString, NSURL};
use uncut_media::capture::{Access, Right};

const PRIVACY: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_";
/// The question stays on the screen until the user answers it.
const LONGEST_THOUGHT: Duration = Duration::from_secs(300);

/// macOS doesn't tell a "no" to the screen from a question that was never asked.
static HAS_ASKED_FOR_SCREEN: AtomicBool = AtomicBool::new(false);

pub fn access(right: Right) -> Access {
    if right != Right::Screen {
        return access_to_device(right);
    }
    if CGPreflightScreenCaptureAccess() {
        return Access::Allowed;
    }
    match HAS_ASKED_FOR_SCREEN.load(Ordering::Relaxed) {
        true => Access::Refused,
        false => Access::NotAsked,
    }
}

pub fn ask(right: Right) -> Access {
    let now = access(right);
    if now != Access::NotAsked {
        return now;
    }
    if right == Right::Screen {
        CGRequestScreenCaptureAccess();
        HAS_ASKED_FOR_SCREEN.store(true, Ordering::Relaxed);
        return access(right);
    }
    let (answered, answer) = crossbeam_channel::bounded(1);
    let tell = RcBlock::new(move |_: Bool| {
        answered.try_send(()).ok();
    });
    // SAFETY: the media type is one of the two that macOS asks about, and the block may run on any
    // thread.
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(media(right), &tell) };
    answer.recv_timeout(LONGEST_THOUGHT).ok();
    access(right)
}

fn media(right: Right) -> &'static objc2_av_foundation::AVMediaType {
    // SAFETY: constants of AVFoundation.
    let media = unsafe {
        match right {
            Right::Microphone => AVMediaTypeAudio,
            _ => AVMediaTypeVideo,
        }
    };
    media.expect("AVFoundation has its media types")
}

fn access_to_device(right: Right) -> Access {
    // SAFETY: the media type is one of the two that macOS asks about.
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media(right)) };
    match status {
        AVAuthorizationStatus::Authorized => Access::Allowed,
        AVAuthorizationStatus::NotDetermined => Access::NotAsked,
        AVAuthorizationStatus::Restricted => Access::Restricted,
        _ => Access::Refused,
    }
}

pub fn open_settings(right: Right) {
    let page = match right {
        Right::Screen => "ScreenCapture",
        Right::Camera => "Camera",
        Right::Microphone => "Microphone",
    };
    let address = NSString::from_str(&format!("{PRIVACY}{page}"));
    if let Some(address) = NSURL::URLWithString(&address) {
        NSWorkspace::sharedWorkspace().openURL(&address);
    }
}
