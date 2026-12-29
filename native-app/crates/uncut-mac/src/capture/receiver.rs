//! The object that the system calls with every picture and sound.

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::{
    AVCaptureAudioDataOutputSampleBufferDelegate, AVCaptureConnection, AVCaptureOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate,
};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{SCStream, SCStreamDelegate, SCStreamOutput, SCStreamOutputType};

pub enum Told<'a> {
    Sample(&'a CMSampleBuffer),
    /// The system stopped a recording of the screen.
    Stopped(&'a NSError),
    /// The window that is recorded was closed.
    Closed,
}

pub type Tell = Box<dyn Fn(Told<'_>) + Send + Sync>;

define_class!(
    // SAFETY: NSObject may be subclassed, and the class has no Drop.
    #[unsafe(super(NSObject))]
    #[ivars = Tell]
    pub struct Receiver;

    // SAFETY: the protocol asks for nothing more.
    unsafe impl NSObjectProtocol for Receiver {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Receiver {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn device_sent(
            &self,
            _: &AVCaptureOutput,
            sample: &CMSampleBuffer,
            _: &AVCaptureConnection,
        ) {
            self.ivars()(Told::Sample(sample));
        }
    }

    // SAFETY: its method is the one above.
    unsafe impl AVCaptureAudioDataOutputSampleBufferDelegate for Receiver {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl SCStreamOutput for Receiver {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn stream_sent(&self, _: &SCStream, sample: &CMSampleBuffer, _: SCStreamOutputType) {
            self.ivars()(Told::Sample(sample));
        }
    }

    // SAFETY: the method has the signature of the protocol.
    unsafe impl SCStreamDelegate for Receiver {
        #[unsafe(method(stream:didStopWithError:))]
        fn stream_stopped(&self, _: &SCStream, error: &NSError) {
            self.ivars()(Told::Stopped(error));
        }

        #[unsafe(method(streamDidBecomeInactive:))]
        fn stream_emptied(&self, _: &SCStream) {
            self.ivars()(Told::Closed);
        }
    }
);

impl Receiver {
    pub fn new(tell: Tell) -> Retained<Self> {
        let this = Self::alloc().set_ivars(tell);
        // SAFETY: the initialiser of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}
