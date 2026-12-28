//! What a screen or window shows, and what this Mac plays, through ScreenCaptureKit.

use std::time::Duration;

use block2::RcBlock;
use crossbeam_channel::Sender;
use dispatch2::DispatchQueue;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_graphics::kCGColorSpaceSRGB;
use objc2_core_media::CMTime;
use objc2_core_video::{
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{
    SCContentFilter, SCStream, SCStreamConfiguration, SCStreamOutputType,
};
use uncut_media::Rate;
use uncut_media::capture::{CaptureProblem, SOUND_RATE, TakePlan};

use super::lasting::{Stopped, keep_open};
use super::receiver::{Receiver, Told};
use super::samples::{Picture, heard, sound_of};
use super::sources::{Desktop, fitted, problem_of, size_of};
use super::{Arrival, Running};

/// What the encoder of every Mac takes, either way round.
const MOST_PIXELS: (u32, u32) = (3840, 2160);
/// Pictures that the system may have under way. It allows 8.
const QUEUE: isize = 8;
const LONGEST_START: Duration = Duration::from_secs(10);
const LONGEST_STOP: Duration = Duration::from_secs(3);

struct Stream {
    stream: Retained<SCStream>,
    _receiver: Retained<Receiver>,
}

// SAFETY: a stream may be stopped from any thread, and nothing else is done with it.
unsafe impl Send for Stream {}

pub fn open_picture(
    source: &str,
    plan: &TakePlan,
    arrivals: Sender<Arrival>,
) -> Result<Running, CaptureProblem> {
    let gone = || CaptureProblem::Gone("That screen or window".into());
    let filter = Desktop::now(false)?.filter(source, &plan.left_out);
    let filter = filter.ok_or_else(gone)?;
    let (width, height) = recorded_size(size_of(&filter));
    let picture = Rate::of(plan.fps).picture();
    // SAFETY: the values are of the kinds that these settings take, and the constants are
    // CoreGraphics' and CoreVideo's.
    let settings = unsafe {
        let settings = SCStreamConfiguration::new();
        settings.setWidth(width);
        settings.setHeight(height);
        settings
            .setMinimumFrameInterval(CMTime::new(picture.ticks(), picture.scale().cast_signed()));
        settings.setQueueDepth(QUEUE);
        settings.setShowsCursor(true);
        settings.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        settings.setColorMatrix(kCVImageBufferYCbCrMatrix_ITU_R_709_2);
        settings.setColorSpaceName(kCGColorSpaceSRGB);
        settings.setIgnoreShadowsSingleWindow(true);
        settings
    };
    let stopped = arrivals.clone();
    start(
        &filter,
        &settings,
        SCStreamOutputType::Screen,
        move |sample, at| {
            if let Some(picture) = Picture::of(sample) {
                arrivals.try_send(Arrival::Picture(at, picture)).ok();
            }
        },
        move |problem| {
            stopped.try_send(Arrival::Ended(problem)).ok();
        },
    )
}

fn recorded_size(size: (f64, f64)) -> (usize, usize) {
    let (long, short) = MOST_PIXELS;
    let is_tall = size.1 > size.0;
    fitted(
        size,
        if is_tall {
            (short, long)
        } else {
            (long, short)
        },
    )
}

/// Uncut's own sound isn't in it. Any display carries it, and it goes on when that one goes away.
pub fn open_sound(arrivals: Sender<Arrival>) -> Result<Running, CaptureProblem> {
    let heard = arrivals.clone();
    keep_open(
        move |stopped| open_sound_once(heard.clone(), stopped),
        arrivals,
    )
}

fn open_sound_once(arrivals: Sender<Arrival>, stopped: Stopped) -> Result<Running, CaptureProblem> {
    const NO_DISPLAY: &str = "The sound of the Mac can't be recorded while no display is on.";
    let filter = Desktop::now(false)?.any_screen();
    let filter = filter.ok_or_else(|| CaptureProblem::Failed(NO_DISPLAY.into()))?;
    // SAFETY: the values are of the kinds that these settings take.
    let settings = unsafe {
        let settings = SCStreamConfiguration::new();
        settings.setWidth(2);
        settings.setHeight(2);
        settings.setMinimumFrameInterval(CMTime::new(1, 1));
        settings.setCapturesAudio(true);
        settings.setExcludesCurrentProcessAudio(true);
        settings.setSampleRate(SOUND_RATE as isize);
        settings.setChannelCount(2);
        settings
    };
    start(
        &filter,
        &settings,
        SCStreamOutputType::Audio,
        move |sample, at| {
            if let Some(arrival) = heard(at, sample, "The sound of the Mac", sound_of) {
                arrivals.try_send(arrival).ok();
            }
        },
        move |problem| {
            stopped.try_send(problem).ok();
        },
    )
}

/// ScreenCaptureKit times its samples with the computer's clock.
fn start(
    filter: &SCContentFilter,
    settings: &SCStreamConfiguration,
    kind: SCStreamOutputType,
    take: impl Fn(&objc2_core_media::CMSampleBuffer, f64) + Send + Sync + 'static,
    stopped: impl Fn(CaptureProblem) + Send + Sync + 'static,
) -> Result<Running, CaptureProblem> {
    let receiver = Receiver::new(Box::new(move |told| match told {
        Told::Sample(sample) => {
            // SAFETY: the sample is alive.
            let at = unsafe { sample.presentation_time_stamp().seconds() };
            take(sample, at);
        }
        Told::Stopped(error) => stopped(ended(error)),
        Told::Closed => stopped(CaptureProblem::Gone("The window".into())),
    }));
    let queue = DispatchQueue::new("uncut.screen", None);
    // SAFETY: the receiver has the methods of both protocols and lives as long as the stream, and
    // the queue is serial.
    let stream = unsafe {
        let stream = SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            filter,
            settings,
            Some(ProtocolObject::from_ref(&*receiver)),
        );
        let output = ProtocolObject::from_ref(&*receiver);
        stream
            .addStreamOutput_type_sampleHandlerQueue_error(output, kind, Some(&queue))
            .map_err(|error| problem_of(Some(&error)))?;
        stream
    };
    let (started, wait) = crossbeam_channel::bounded(1);
    let tell = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: the system passes an error that is alive for the call, or null.
        let error = unsafe { error.as_ref() };
        started
            .try_send(error.map(|error| problem_of(Some(error))))
            .ok();
    });
    // SAFETY: the block may run on any thread.
    unsafe { stream.startCaptureWithCompletionHandler(Some(&tell)) };
    match wait.recv_timeout(LONGEST_START) {
        Ok(None) => Ok(Box::new(Stream {
            stream,
            _receiver: receiver,
        })),
        Ok(Some(problem)) => Err(problem),
        Err(_) => Err(CaptureProblem::Failed(
            "macOS didn't start the recording.".into(),
        )),
    }
}

/// The user can also stop a recording from the menu bar.
fn ended(error: &NSError) -> CaptureProblem {
    const STOPPED_BY_USER: isize = -3817;
    match error.code() {
        STOPPED_BY_USER => {
            CaptureProblem::Failed("The recording was stopped in the menu bar.".into())
        }
        _ => CaptureProblem::Gone("The screen or window".into()),
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let (stopped, wait) = crossbeam_channel::bounded(1);
        let tell = RcBlock::new(move |_: *mut NSError| {
            stopped.try_send(()).ok();
        });
        // SAFETY: the stream is alive, and the block may run on any thread.
        unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&tell)) };
        wait.recv_timeout(LONGEST_STOP).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_screen_keeps_as_many_pixels_as_a_wide_one() {
        assert_eq!(recorded_size((2560.0, 1440.0)), (2560, 1440));
        assert_eq!(recorded_size((1440.0, 2560.0)), (1440, 2560));
        assert_eq!(recorded_size((5120.0, 2880.0)), (3840, 2160));
        assert_eq!(recorded_size((2880.0, 5120.0)), (2160, 3840));
    }
}
