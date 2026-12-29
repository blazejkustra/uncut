//! The unsafe edge to `AVAssetWriter`: an mp4 with one track of finished pictures and one of sound.

use std::path::Path;

use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterStatus, AVFileTypeMPEG4, AVMediaTypeAudio,
    AVMediaTypeVideo,
};
use objc2_core_audio_types::kAudioFormatMPEG4AAC;
use objc2_core_media::{CMSampleBuffer, CMTime, kCMTimeZero};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL, ns_string};
use uncut_media::{MediaError, Rate};

use super::sample::SOUND_RATE;

const NO_SPACE: isize = libc::ENOSPC as isize;
const DISK_FULL: isize = -11807;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Track {
    Pictures,
    Sound,
}

pub(super) struct Writer {
    file: Retained<AVAssetWriter>,
    pictures: Retained<AVAssetWriterInput>,
    sound: Option<Retained<AVAssetWriterInput>>,
}

// SAFETY: AVAssetWriter and its inputs may be used from any thread, one at a time, and `Writer`
// isn't `Sync`.
unsafe impl Send for Writer {}

impl Writer {
    /// `first` tells what the pictures are encoded as. `sound_bitrate` is `None` without sound.
    pub fn start(
        path: &Path,
        first: &CMSampleBuffer,
        rate: Rate,
        sound_bitrate: Option<u32>,
    ) -> Result<Self, MediaError> {
        // SAFETY: the sample is alive, and the constants are AVFoundation's.
        let (format, file_type, video, audio) = unsafe {
            (
                first.format_description(),
                AVFileTypeMPEG4,
                AVMediaTypeVideo,
                AVMediaTypeAudio,
            )
        };
        let (Some(file_type), Some(video), Some(audio)) = (file_type, video, audio) else {
            return Err(MediaError::Encoder("AVFoundation isn't there".into()));
        };
        let path = path
            .to_str()
            .ok_or_else(|| MediaError::Encoder("AVFoundation needs a path that is text".into()))?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        // SAFETY: the type is one that writers know. The settings are complete, as the inputs
        // demand, and an input is added before the writing starts.
        let writer = unsafe {
            let file = AVAssetWriter::assetWriterWithURL_fileType_error(&url, file_type)
                .map_err(|error| problem_of(&error))?;
            file.setShouldOptimizeForNetworkUse(true);
            let pictures =
                AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings_sourceFormatHint(
                    video,
                    None,
                    format.as_deref(),
                );
            pictures.setExpectsMediaDataInRealTime(false);
            pictures.setMediaTimeScale(rate.num.cast_signed());
            file.addInput(&pictures);
            let sound = sound_bitrate.map(|bitrate| {
                let settings = sound_settings(bitrate);
                let sound = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                    audio,
                    Some(&settings),
                );
                sound.setExpectsMediaDataInRealTime(false);
                file.addInput(&sound);
                sound
            });
            Self {
                file,
                pictures,
                sound,
            }
        };
        // SAFETY: the writer has its inputs and hasn't started yet.
        unsafe {
            if !writer.file.startWriting() {
                return Err(writer.problem());
            }
            writer.file.startSessionAtSourceTime(kCMTimeZero);
        }
        Ok(writer)
    }

    fn input(&self, track: Track) -> Option<&AVAssetWriterInput> {
        match track {
            Track::Pictures => Some(&self.pictures),
            Track::Sound => self.sound.as_deref(),
        }
    }

    pub fn is_ready_for(&self, track: Track) -> bool {
        // SAFETY: the input is alive.
        self.input(track)
            .is_some_and(|input| unsafe { input.isReadyForMoreMediaData() })
    }

    /// An error once the writer has given up.
    pub fn check(&self) -> Result<(), MediaError> {
        // SAFETY: the writer is alive.
        if unsafe { self.file.status() } == AVAssetWriterStatus::Writing {
            return Ok(());
        }
        Err(self.problem())
    }

    /// Only while the track is ready.
    pub fn append(&self, track: Track, sample: &CMSampleBuffer) -> Result<(), MediaError> {
        self.check()?;
        let Some(input) = self.input(track) else {
            return Ok(());
        };
        // SAFETY: the writer is writing and the input isn't finished. An input that isn't ready
        // raises an exception, so callers ask first.
        if unsafe { input.appendSampleBuffer(sample) } {
            return Ok(());
        }
        Err(self.problem())
    }

    /// No more comes on this track.
    pub fn end(&self, track: Track) {
        if let Some(input) = self.input(track) {
            // SAFETY: the writer is writing, and nothing is appended afterwards.
            unsafe { input.markAsFinished() };
        }
    }

    /// Blocks until the file is complete and closed.
    pub fn finish(&self, end: CMTime) -> Result<(), MediaError> {
        self.check()?;
        // SAFETY: the writer is writing and both inputs are finished.
        unsafe { self.file.endSessionAtSourceTime(end) };
        #[expect(
            deprecated,
            reason = "the call with a handler doesn't wait, and there is nothing else to do"
        )]
        // SAFETY: the writer is writing and both inputs are finished.
        let is_finished = unsafe { self.file.finishWriting() };
        if is_finished {
            return Ok(());
        }
        Err(self.problem())
    }

    /// Removes the file.
    pub fn cancel(&self) {
        if self.check().is_ok() {
            // SAFETY: the writer is writing.
            unsafe { self.file.cancelWriting() };
        }
    }

    fn problem(&self) -> MediaError {
        // SAFETY: the writer is alive.
        let error = unsafe { self.file.error() };
        error.map_or_else(
            || MediaError::Encoder("AVFoundation stopped writing".into()),
            |error| problem_of(&error),
        )
    }
}

pub(crate) fn sound_settings(bitrate: u32) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys = [
        ns_string!("AVFormatIDKey"),
        ns_string!("AVSampleRateKey"),
        ns_string!("AVNumberOfChannelsKey"),
        ns_string!("AVEncoderBitRateKey"),
    ];
    let values = [
        NSNumber::new_u32(kAudioFormatMPEG4AAC),
        NSNumber::new_i32(SOUND_RATE),
        NSNumber::new_i32(2),
        NSNumber::new_u32(bitrate),
    ];
    let values: [&AnyObject; 4] = values.each_ref().map(|value| value.as_ref());
    NSDictionary::from_slices(&keys, &values)
}

/// The reason often lies one deeper.
pub(crate) fn problem_of(error: &NSError) -> MediaError {
    let reason = error.localizedDescription().to_string();
    let mut details = String::new();
    let mut next = Some(error.retain());
    while let Some(error) = next {
        let is_posix = error.domain().to_string() == "NSPOSIXErrorDomain";
        if error.code() == DISK_FULL || is_posix && error.code() == NO_SPACE {
            return MediaError::DiskFull;
        }
        details = format!("{details} {} {}", error.domain(), error.code());
        next = error.underlyingErrors().firstObject();
    }
    tracing::warn!("macOS said: {reason}{details}");
    let reason = reason.trim_end_matches('.');
    MediaError::Encoder(format!("macOS says \"{reason}\""))
}
