use std::sync::{Arc, OnceLock};

use objc2::rc::Retained;
use objc2_av_foundation::{
    AVCaptureDevice, AVCaptureDeviceDiscoverySession, AVCaptureDeviceInput,
    AVCaptureDevicePosition, AVCaptureDeviceTypeBuiltInWideAngleCamera,
    AVCaptureDeviceTypeContinuityCamera, AVCaptureDeviceTypeExternal,
    AVCaptureDeviceTypeMicrophone, AVCaptureOutput, AVCaptureSession, AVMediaType,
    AVMediaTypeAudio, AVMediaTypeVideo,
};
use objc2_core_media::{CMClock, CMSampleBuffer, CMSyncConvertTime};
use objc2_foundation::{NSArray, NSString};
use uncut_media::capture::{CaptureProblem, Device};

use super::receiver::{Receiver, Told};

pub fn cameras() -> Vec<Device> {
    // SAFETY: constants of AVFoundation.
    let (kinds, media) = unsafe {
        let kinds = [
            AVCaptureDeviceTypeBuiltInWideAngleCamera,
            AVCaptureDeviceTypeExternal,
            AVCaptureDeviceTypeContinuityCamera,
        ];
        (kinds, AVMediaTypeVideo)
    };
    found(&NSArray::from_slice(&kinds), media)
}

pub fn microphones() -> Vec<Device> {
    // SAFETY: constants of AVFoundation.
    let (kinds, media) = unsafe { ([AVCaptureDeviceTypeMicrophone], AVMediaTypeAudio) };
    found(&NSArray::from_slice(&kinds), media)
}

/// The one the user chose in System Settings comes first.
fn found(
    kinds: &NSArray<objc2_av_foundation::AVCaptureDeviceType>,
    media: Option<&'static AVMediaType>,
) -> Vec<Device> {
    let Some(media) = media else {
        return Vec::new();
    };
    // SAFETY: the kinds and the media type are AVFoundation's own.
    unsafe {
        let session =
            AVCaptureDeviceDiscoverySession::discoverySessionWithDeviceTypes_mediaType_position(
                kinds,
                Some(media),
                AVCaptureDevicePosition::Unspecified,
            );
        let usual = AVCaptureDevice::defaultDeviceWithMediaType(media);
        let usual = usual.map(|device| device.uniqueID().to_string());
        let devices = session.devices();
        let mut devices: Vec<_> = devices.iter().map(|device| described(&device)).collect();
        devices.sort_by_key(|device| Some(&device.id) != usual.as_ref());
        devices
    }
}

/// # Safety
/// The device is alive.
unsafe fn described(device: &AVCaptureDevice) -> Device {
    // SAFETY: the device is alive.
    unsafe {
        Device {
            id: device.uniqueID().to_string(),
            name: device.localizedName().to_string(),
        }
    }
}

/// The clock that a device's samples are timed with. It isn't the computer's.
struct Clock(Retained<CMClock>);

// SAFETY: clocks may be asked from any thread.
unsafe impl Send for Clock {}
// SAFETY: as above.
unsafe impl Sync for Clock {}

/// A camera or microphone that sends what it sees or hears to an output.
pub struct Session {
    session: Retained<AVCaptureSession>,
    _receiver: Retained<Receiver>,
}

// SAFETY: a session may be stopped from any thread, and nothing else is done with it.
unsafe impl Send for Session {}

/// Gets each sample with the time of the computer's clock.
pub type Take = Box<dyn Fn(f64, &CMSampleBuffer) + Send + Sync>;

impl Session {
    /// `connect` sets up the output, and tells the session what it should send.
    pub fn start(
        id: &str,
        take: Take,
        connect: impl FnOnce(&AVCaptureSession, &Receiver) -> Retained<AVCaptureOutput>,
    ) -> Result<Self, CaptureProblem> {
        let refused = |why: &str| CaptureProblem::Failed(why.to_string());
        let clock = Arc::<OnceLock<Clock>>::default();
        let timed = Arc::clone(&clock);
        // What comes before the clock is known comes before the take too.
        let receiver = Receiver::new(Box::new(move |told| {
            if let (Told::Sample(sample), Some(clock)) = (told, timed.get()) {
                take(host_time(clock, sample), sample);
            }
        }));
        // SAFETY: the device, the input and the output are alive, and the session is asked before
        // each of them is added.
        let session = unsafe {
            let device = AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id))
                .ok_or_else(|| CaptureProblem::Gone("That device".into()))?;
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                .map_err(|error| refused(&error.localizedDescription().to_string()))?;
            let session = AVCaptureSession::new();
            session.beginConfiguration();
            if !session.canAddInput(&input) {
                return Err(refused(
                    "The device can't be used. Another app may have it.",
                ));
            }
            session.addInput(&input);
            let output = connect(&session, &receiver);
            if !session.canAddOutput(&output) {
                return Err(refused("The device can't be recorded."));
            }
            session.addOutput(&output);
            session.commitConfiguration();
            session.startRunning();
            if !session.isRunning() {
                return Err(refused("The device didn't start. Another app may have it."));
            }
            session
        };
        // SAFETY: the session is alive.
        let of_session = unsafe { session.synchronizationClock() };
        // SAFETY: the host's clock lives for ever.
        let of_session = of_session.unwrap_or_else(|| unsafe { CMClock::host_time_clock() }.into());
        clock.set(Clock(of_session)).ok();
        Ok(Self {
            session,
            _receiver: receiver,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the session is alive. The call waits until it has stopped.
        unsafe { self.session.stopRunning() };
    }
}

fn host_time(clock: &Clock, sample: &CMSampleBuffer) -> f64 {
    // SAFETY: the sample and the clocks are alive.
    unsafe {
        let time = sample.presentation_time_stamp();
        let host = CMClock::host_time_clock();
        CMSyncConvertTime(time, &clock.0, &host).seconds()
    }
}

/// Seconds of the computer's clock.
pub fn now() -> f64 {
    // SAFETY: the clock lives for ever.
    unsafe { CMClock::host_time_clock().time().seconds() }
}
