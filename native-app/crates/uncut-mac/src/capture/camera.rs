use std::sync::{Arc, Mutex, PoisonError};

use crossbeam_channel::Sender;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_av_foundation::{
    AVCaptureSession, AVCaptureSessionPreset1280x720, AVCaptureSessionPreset1920x1080,
    AVCaptureVideoDataOutput,
};
use objc2_core_foundation::CFString;
use objc2_core_video::{
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use uncut_media::capture::{CaptureProblem, Shot, Watch};
use uncut_media::trouble;

use super::Arrival;
use super::devices::{Session, Take};
use super::samples::Picture;

/// Enough for the small picture before a take.
const WATCHED_HEIGHT: u32 = 720;

pub fn open(id: &str, height: u32, arrivals: Sender<Arrival>) -> Result<Session, CaptureProblem> {
    let take: Take = Box::new(move |at, sample| {
        if let Some(picture) = Picture::of(sample) {
            arrivals.try_send(Arrival::Picture(at, picture)).ok();
        }
    });
    Session::start(id, take, |session, receiver| {
        prefer_height(session, height);
        // SAFETY: the setting is a pixel format that every camera output gives, and the queue is
        // serial.
        unsafe {
            let output = AVCaptureVideoDataOutput::new();
            output.setVideoSettings(Some(&planes()));
            output.setAlwaysDiscardsLateVideoFrames(false);
            let queue = DispatchQueue::new("uncut.camera", None);
            output.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(receiver)),
                Some(&queue),
            );
            output.into_super()
        }
    })
}

/// Without it the camera sends the best it has.
fn prefer_height(session: &AVCaptureSession, height: u32) {
    // SAFETY: the presets are AVFoundation's, and the session is asked before it gets one.
    unsafe {
        let preset = match height {
            ..=720 => AVCaptureSessionPreset1280x720,
            _ => AVCaptureSessionPreset1920x1080,
        };
        if session.canSetSessionPreset(preset) {
            session.setSessionPreset(preset);
        }
    }
}

fn planes() -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: a constant of CoreVideo.
    let key: &CFString = unsafe { kCVPixelBufferPixelFormatTypeKey };
    let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
    let format: &AnyObject = &format;
    let key: &NSString = key.as_ref();
    NSDictionary::from_slices(&[key], &[format])
}

struct Watched {
    newest: Arc<Mutex<Option<Picture>>>,
    _session: Session,
}

pub fn watch(id: &str) -> Result<Box<dyn Watch>, CaptureProblem> {
    let newest = Arc::<Mutex<Option<Picture>>>::default();
    let (seen, pictures) = crossbeam_channel::bounded(2);
    let session = open(id, WATCHED_HEIGHT, seen)?;
    let kept = Arc::clone(&newest);
    let keep = move || {
        for arrival in pictures {
            if let Arrival::Picture(_, picture) = arrival {
                *kept.lock().unwrap_or_else(PoisonError::into_inner) = Some(picture);
            }
        }
    };
    let thread = std::thread::Builder::new().name("uncut-camera".into());
    let failed = |error: std::io::Error| CaptureProblem::Failed(trouble::sentence(&error));
    thread.spawn(keep).map_err(failed)?;
    Ok(Box::new(Watched {
        newest,
        _session: session,
    }))
}

impl Watch for Watched {
    fn picture(&self, height: u32) -> Option<Shot> {
        let newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        let newest = newest.clone();
        newest?.small(height)
    }
}
