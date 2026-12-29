//! A file of pictures or of sound that is written while it is recorded. Every second it is
//! made complete up to a moment before, so that a crash loses its last seconds only.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVAssetWriterStatus,
    AVFileTypeMPEG4, AVMediaTypeAudio, AVMediaTypeVideo, AVVideoAllowFrameReorderingKey,
    AVVideoAverageBitRateKey, AVVideoCodecKey, AVVideoCodecTypeH264,
    AVVideoColorPrimaries_ITU_R_709_2, AVVideoColorPrimariesKey, AVVideoColorPropertiesKey,
    AVVideoCompressionPropertiesKey, AVVideoExpectedSourceFrameRateKey, AVVideoHeightKey,
    AVVideoMaxKeyFrameIntervalDurationKey, AVVideoProfileLevelH264HighAutoLevel,
    AVVideoProfileLevelKey, AVVideoTransferFunction_ITU_R_709_2, AVVideoTransferFunctionKey,
    AVVideoWidthKey, AVVideoYCbCrMatrix_ITU_R_709_2, AVVideoYCbCrMatrixKey,
};
use objc2_core_media::{CMTime, kCMTimeZero};
use objc2_foundation::{NSCopying as _, NSDictionary, NSNumber, NSString, NSURL};
use uncut_media::capture::{CaptureProblem, Piece};
use uncut_media::{MediaError, Rate};

use super::samples::Picture;
use crate::encode::sample::SoundFormat;
use crate::encode::writer::{problem_of, sound_settings};

const COMPLETE_EVERY: i64 = 1;
const SOUND_BITS: u32 = 192_000;
const BITS_PER_PIXEL: f64 = 0.14;
const FEWEST_BITS: f64 = 8_000_000.0;
const MOST_BITS: f64 = 60_000_000.0;
/// Silence is written in pieces of this many samples.
const SILENCE: usize = 4800;
const LONGEST_WAIT: Duration = Duration::from_secs(5);

pub struct TakeFile {
    writer: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    adaptor: Option<Retained<AVAssetWriterInputPixelBufferAdaptor>>,
    sound: Option<SoundFormat>,
    path: PathBuf,
    rate: Rate,
    samples: u64,
}

// SAFETY: a writer and its input may be used from any thread, one at a time, and `TakeFile` isn't
// `Sync`.
unsafe impl Send for TakeFile {}

impl TakeFile {
    pub fn of_pictures(path: &Path, size: (u32, u32), rate: Rate) -> Result<Self, CaptureProblem> {
        // SAFETY: a constant of AVFoundation.
        let video = unsafe { AVMediaTypeVideo }.expect("AVFoundation has its media types");
        // SAFETY: the settings are complete and of the types their keys ask for.
        let input = unsafe {
            AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                video,
                Some(&picture_settings(size, rate)),
            )
        };
        // SAFETY: the input is for pictures and isn't used by a writer yet.
        let adaptor = unsafe {
            input.setMediaTimeScale(rate.num.cast_signed());
            AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(&input, None)
        };
        Self::start(path, input, Some(adaptor), None, rate)
    }

    pub fn of_sound(path: &Path, rate: Rate) -> Result<Self, CaptureProblem> {
        // SAFETY: a constant of AVFoundation.
        let audio = unsafe { AVMediaTypeAudio }.expect("AVFoundation has its media types");
        // SAFETY: the settings are complete and of the types their keys ask for.
        let input = unsafe {
            AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                audio,
                Some(&sound_settings(SOUND_BITS)),
            )
        };
        let sound = SoundFormat::new().map_err(problem)?;
        Self::start(path, input, None, Some(sound), rate)
    }

    fn start(
        path: &Path,
        input: Retained<AVAssetWriterInput>,
        adaptor: Option<Retained<AVAssetWriterInputPixelBufferAdaptor>>,
        sound: Option<SoundFormat>,
        rate: Rate,
    ) -> Result<Self, CaptureProblem> {
        let text = path.to_str();
        let text = text.ok_or_else(|| CaptureProblem::Failed("The path isn't text.".into()))?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(text));
        // SAFETY: the type is one that writers know, the input is added before the writing starts,
        // and nothing else uses it.
        let writer = unsafe {
            let kind = AVFileTypeMPEG4.expect("AVFoundation has its file types");
            let writer =
                AVAssetWriter::initWithURL_fileType_error(AVAssetWriter::alloc(), &url, kind)
                    .map_err(|error| problem(problem_of(&error)))?;
            writer.setMovieFragmentInterval(CMTime::new(COMPLETE_EVERY, 1));
            input.setExpectsMediaDataInRealTime(true);
            writer.addInput(&input);
            writer.startWriting();
            writer
        };
        let file = Self {
            writer,
            input,
            adaptor,
            sound,
            path: path.to_path_buf(),
            rate,
            samples: 0,
        };
        file.check()?;
        // SAFETY: the writer is writing.
        unsafe { file.writer.startSessionAtSourceTime(kCMTimeZero) };
        Ok(file)
    }

    fn check(&self) -> Result<(), CaptureProblem> {
        // SAFETY: the writer is alive.
        if unsafe { self.writer.status() } == AVAssetWriterStatus::Writing {
            return Ok(());
        }
        Err(self.why())
    }

    fn why(&self) -> CaptureProblem {
        // SAFETY: the writer is alive.
        let error = unsafe { self.writer.error() };
        error.map_or_else(
            || CaptureProblem::Failed("AVFoundation stopped writing.".into()),
            |error| problem(problem_of(&error)),
        )
    }

    /// An input that isn't ready raises an exception when it is given something.
    fn wait_until_ready(&self) -> Result<(), CaptureProblem> {
        let since = Instant::now();
        // SAFETY: the input is alive.
        while !unsafe { self.input.isReadyForMoreMediaData() } {
            self.check()?;
            if since.elapsed() > LONGEST_WAIT {
                return Err(CaptureProblem::Failed(
                    "This Mac can't write the recording fast enough.".into(),
                ));
            }
            thread::sleep(Duration::from_millis(2));
        }
        self.check()
    }

    pub fn show(&self, picture: &Picture, frame: u64) -> Result<(), CaptureProblem> {
        let Some(adaptor) = &self.adaptor else {
            return Ok(());
        };
        self.wait_until_ready()?;
        // SAFETY: the input is ready, and the times go up from frame to frame.
        let is_taken =
            unsafe { adaptor.appendPixelBuffer_withPresentationTime(&picture.0, self.time(frame)) };
        if is_taken { Ok(()) } else { Err(self.why()) }
    }

    pub fn hear(&mut self, piece: &Piece) -> Result<(), CaptureProblem> {
        match piece {
            Piece::Samples(samples) => self.append(samples),
            Piece::Silence(count) => {
                let quiet = [[0.0; 2]; SILENCE];
                let mut left = *count as usize;
                while left > 0 {
                    let now = left.min(SILENCE);
                    self.append(&quiet[..now])?;
                    left -= now;
                }
                Ok(())
            }
        }
    }

    fn append(&mut self, samples: &[[f32; 2]]) -> Result<(), CaptureProblem> {
        let Some(sound) = &self.sound else {
            return Ok(());
        };
        let sample = sound.sample(samples, self.samples).map_err(problem)?;
        self.wait_until_ready()?;
        // SAFETY: the input is ready, and each sample begins where the last one ended.
        let is_taken = unsafe { self.input.appendSampleBuffer(&sample) };
        self.samples += samples.len() as u64;
        if is_taken { Ok(()) } else { Err(self.why()) }
    }

    fn time(&self, frame: u64) -> CMTime {
        let ticks = frame.cast_signed() * i64::from(self.rate.den);
        // SAFETY: it has no conditions.
        unsafe { CMTime::new(ticks, self.rate.num.cast_signed()) }
    }

    /// Blocks until the file is complete. It lasts exactly `frames`.
    pub fn finish(self, frames: u64) -> Result<PathBuf, CaptureProblem> {
        self.check()?;
        // SAFETY: the writer is writing, and nothing is appended afterwards.
        unsafe {
            self.input.markAsFinished();
            self.writer.endSessionAtSourceTime(self.time(frames));
        }
        #[expect(
            deprecated,
            reason = "the call with a handler doesn't wait, and there is nothing else to do"
        )]
        // SAFETY: the writer is writing and its input is finished.
        let is_finished = unsafe { self.writer.finishWriting() };
        if is_finished {
            return Ok(self.path);
        }
        Err(self.why())
    }

    /// Removes the file.
    pub fn cancel(self) {
        if self.check().is_ok() {
            // SAFETY: the writer is writing.
            unsafe { self.writer.cancelWriting() };
        }
        std::fs::remove_file(&self.path).ok();
    }
}

fn problem(error: MediaError) -> CaptureProblem {
    match error {
        MediaError::DiskFull => CaptureProblem::DiskFull,
        other => CaptureProblem::Failed(other.to_string()),
    }
}

/// A key frame each second lets the timeline jump around in it at once.
fn picture_settings(
    (width, height): (u32, u32),
    rate: Rate,
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let fps = rate.per_second();
    let bits = f64::from(width) * f64::from(height) * fps * BITS_PER_PIXEL;
    let bits = bits.clamp(FEWEST_BITS, MOST_BITS);
    let number = |value: f64| -> Retained<AnyObject> { NSNumber::new_f64(value).into() };
    let whole = |value: i32| -> Retained<AnyObject> { NSNumber::new_i32(value).into() };
    let word = |value: Option<&NSString>| -> Retained<AnyObject> {
        value.expect("AVFoundation has its constants").copy().into()
    };
    // SAFETY: constants of AVFoundation.
    unsafe {
        let encoder = dictionary(&[
            (AVVideoAverageBitRateKey, whole(bits as i32)),
            (AVVideoExpectedSourceFrameRateKey, number(fps)),
            (AVVideoMaxKeyFrameIntervalDurationKey, number(1.0)),
            (
                AVVideoAllowFrameReorderingKey,
                NSNumber::new_bool(false).into(),
            ),
            (
                AVVideoProfileLevelKey,
                word(AVVideoProfileLevelH264HighAutoLevel),
            ),
        ]);
        let colour = dictionary(&[
            (
                AVVideoColorPrimariesKey,
                word(AVVideoColorPrimaries_ITU_R_709_2),
            ),
            (
                AVVideoTransferFunctionKey,
                word(AVVideoTransferFunction_ITU_R_709_2),
            ),
            (AVVideoYCbCrMatrixKey, word(AVVideoYCbCrMatrix_ITU_R_709_2)),
        ]);
        dictionary(&[
            (AVVideoCodecKey, word(AVVideoCodecTypeH264)),
            (AVVideoWidthKey, whole(width.cast_signed())),
            (AVVideoHeightKey, whole(height.cast_signed())),
            (AVVideoCompressionPropertiesKey, encoder.into()),
            (AVVideoColorPropertiesKey, colour.into()),
        ])
    }
}

fn dictionary(
    pairs: &[(Option<&'static NSString>, Retained<AnyObject>)],
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let known = pairs
        .iter()
        .filter_map(|(key, value)| Some(((*key)?, &**value)));
    let (keys, values): (Vec<_>, Vec<_>) = known.unzip();
    NSDictionary::from_slices(&keys, &values)
}
