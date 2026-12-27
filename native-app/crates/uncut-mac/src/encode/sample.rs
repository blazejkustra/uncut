//! Pieces of video and sound as CoreMedia passes them around.

use std::ptr::{self, NonNull};

use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked,
    kAudioFormatLinearPCM,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMBlockBuffer, CMFormatDescription, CMSampleBuffer,
    CMSampleTimingInfo, CMTime, kCMBlockBufferAssureMemoryNowFlag, kCMTimeInvalid,
};
use uncut_media::MediaError;
use uncut_media::trouble;

pub(super) const SOUND_RATE: i32 = 48_000;
const FRAME_BYTES: u32 = 8;

/// A compressed picture.
pub(super) struct Encoded(pub CFRetained<CMSampleBuffer>);

// SAFETY: a sample buffer is counted atomically, and nobody writes to one that has been given out.
unsafe impl Send for Encoded {}

/// 48 kHz stereo in floats.
pub(crate) struct SoundFormat(CFRetained<CMFormatDescription>);

// SAFETY: a format description never changes and is counted atomically.
unsafe impl Send for SoundFormat {}

impl SoundFormat {
    pub fn new() -> Result<Self, MediaError> {
        let mut description = AudioStreamBasicDescription {
            mSampleRate: SOUND_RATE.into(),
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
            mBytesPerPacket: FRAME_BYTES,
            mFramesPerPacket: 1,
            mBytesPerFrame: FRAME_BYTES,
            mChannelsPerFrame: 2,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        let mut format = ptr::null();
        // SAFETY: the description and the pointer to write to are valid for the call. There is no
        // layout and no cookie, as their sizes say.
        let status = unsafe {
            CMAudioFormatDescriptionCreate(
                None,
                NonNull::from(&mut description),
                0,
                ptr::null(),
                0,
                ptr::null(),
                None,
                NonNull::from(&mut format),
            )
        };
        let format = created(format.cast_mut(), status)?;
        // SAFETY: a create function gives one reference to its caller.
        Ok(Self(unsafe { CFRetained::from_raw(format) }))
    }

    /// Samples that begin at `from`, counted from the start of the video.
    pub fn sample(
        &self,
        samples: &[[f32; 2]],
        from: u64,
    ) -> Result<CFRetained<CMSampleBuffer>, MediaError> {
        let block = block_with(samples)?;
        // SAFETY: `kCMTimeInvalid` is a constant, and `CMTime::new` has no conditions.
        let timing = unsafe {
            CMSampleTimingInfo {
                duration: CMTime::new(1, SOUND_RATE),
                presentationTimeStamp: CMTime::new(from.cast_signed(), SOUND_RATE),
                decodeTimeStamp: kCMTimeInvalid,
            }
        };
        let size = FRAME_BYTES as usize;
        let mut sample = ptr::null_mut();
        // SAFETY: one timing and one size stand for all samples, as the counts say, and everything
        // outlives the call.
        let status = unsafe {
            CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(&self.0),
                samples.len().cast_signed(),
                1,
                &timing,
                1,
                &size,
                NonNull::from(&mut sample),
            )
        };
        let sample = created(sample, status)?;
        // SAFETY: a create function gives one reference to its caller.
        Ok(unsafe { CFRetained::from_raw(sample) })
    }
}

fn block_with(samples: &[[f32; 2]]) -> Result<CFRetained<CMBlockBuffer>, MediaError> {
    let size = size_of_val(samples);
    let mut block = ptr::null_mut();
    // SAFETY: without a memory block CoreMedia allocates `size` bytes itself, at once.
    let status = unsafe {
        CMBlockBuffer::create_with_memory_block(
            None,
            ptr::null_mut(),
            size,
            None,
            ptr::null(),
            0,
            size,
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        )
    };
    let block = created(block, status)?;
    // SAFETY: a create function gives one reference to its caller.
    let block = unsafe { CFRetained::from_raw(block) };
    // SAFETY: the source has `size` bytes, and so has the block.
    let status = unsafe {
        CMBlockBuffer::replace_data_bytes(NonNull::from(samples).cast(), &block, 0, size)
    };
    if status != 0 {
        return Err(out_of_memory(status));
    }
    Ok(block)
}

fn created<T>(pointer: *mut T, status: i32) -> Result<NonNull<T>, MediaError> {
    NonNull::new(pointer)
        .filter(|_| status == 0)
        .ok_or_else(|| out_of_memory(status))
}

fn out_of_memory(status: i32) -> MediaError {
    MediaError::Encoder(trouble::told("macOS has no memory for a picture", status))
}
