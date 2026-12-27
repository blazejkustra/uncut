//! The unsafe edge to VideoToolbox's encoders.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::mpsc::{Receiver, Sender, channel};

use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMSampleBuffer, CMTime, kCMTimeInvalid, kCMVideoCodecType_H264, kCMVideoCodecType_HEVC,
};
use objc2_core_video::{
    kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferYCbCrMatrix_ITU_R_709_2,
};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionSetProperty,
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ColorPrimaries, kVTCompressionPropertyKey_MaxKeyFrameInterval,
    kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality,
    kVTCompressionPropertyKey_ProfileLevel, kVTCompressionPropertyKey_Quality,
    kVTCompressionPropertyKey_RealTime, kVTCompressionPropertyKey_TransferFunction,
    kVTCompressionPropertyKey_YCbCrMatrix, kVTProfileLevel_H264_High_AutoLevel,
    kVTProfileLevel_HEVC_Main_AutoLevel,
    kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder,
};
use uncut_media::trouble;
use uncut_media::{Codec, EncodeSettings, MediaError, Quality};

use super::sample::Encoded;
use crate::decode::NativePicture;

/// What the encoder is told beside the size and the colours.
#[derive(Clone, Copy, Debug)]
pub(super) struct Recipe {
    pub codec: Codec,
    /// Pictures from one that can be decoded on its own to the next.
    pub key_frame_every: i32,
    pub is_fast: bool,
    pub amount: Amount,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Amount {
    /// Bits a second.
    Bits(u64),
    /// From 0 to 1.
    Quality(f32),
}

impl Recipe {
    /// H.264 keeps one quality unless a bitrate is asked for, HEVC always aims at one.
    fn of(settings: &EncodeSettings) -> Self {
        let amount = match (settings.bitrate, settings.codec) {
            (Some(bitrate), _) => Amount::Bits(bitrate),
            (None, Codec::Hevc) => Amount::Bits(settings.usual_bitrate()),
            (None, _) => Amount::Quality(constant_quality(settings.quality)),
        };
        Self {
            codec: settings.codec,
            key_frame_every: settings.group_on_the_mac().cast_signed(),
            is_fast: settings.quality == Quality::Draft && settings.codec == Codec::H264,
            amount,
        }
    }
}

pub(super) struct Compressor {
    session: CFRetained<VTCompressionSession>,
    pub encoded: Receiver<Result<Encoded, i32>>,
    /// What the callback writes to. It must stay where it is as long as the session runs.
    _results: Box<Sender<Result<Encoded, i32>>>,
}

// SAFETY: VideoToolbox lets a session be used from any thread, one at a time, and `Compressor`
// isn't `Sync`.
unsafe impl Send for Compressor {}

pub(super) fn is_there_one_for(codec: Codec) -> bool {
    Compressor::create(codec, (1280, 720)).is_ok()
}

impl Compressor {
    pub fn new(settings: &EncodeSettings) -> Result<Self, MediaError> {
        Self::with(settings.size, &Recipe::of(settings))
    }

    pub fn with(size: (u32, u32), recipe: &Recipe) -> Result<Self, MediaError> {
        let compressor = Self::create(recipe.codec, size)?;
        compressor.set_up(recipe)?;
        Ok(compressor)
    }

    fn create(codec: Codec, (width, height): (u32, u32)) -> Result<Self, MediaError> {
        let codec = match codec {
            Codec::H264 => kCMVideoCodecType_H264,
            Codec::Hevc => kCMVideoCodecType_HEVC,
            other => return Err(MediaError::Unsupported(format!("{other:?}"))),
        };
        let (results, encoded) = channel();
        let results = Box::new(results);
        // SAFETY: a constant of VideoToolbox.
        let hardware =
            unsafe { kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder };
        let specification =
            CFDictionary::<CFString, CFBoolean>::from_slices(&[hardware], &[CFBoolean::new(true)]);
        let mut session = ptr::null_mut();
        // SAFETY: every reference outlives the call. What the callback gets is boxed and dropped
        // only after the session has ended.
        let status = unsafe {
            VTCompressionSession::create(
                None,
                width.cast_signed(),
                height.cast_signed(),
                codec,
                Some(specification.as_opaque()),
                None,
                None,
                Some(done),
                ptr::from_ref(&*results).cast_mut().cast(),
                NonNull::from(&mut session),
            )
        };
        let session = NonNull::new(session)
            .filter(|_| status == 0)
            .ok_or_else(|| {
                MediaError::Unsupported(trouble::told("this Mac has no encoder for it", status))
            })?;
        Ok(Self {
            // SAFETY: a create function gives one reference to its caller.
            session: unsafe { CFRetained::from_raw(session) },
            encoded,
            _results: results,
        })
    }

    fn set_up(&self, recipe: &Recipe) -> Result<(), MediaError> {
        // SAFETY: constants of CoreVideo and VideoToolbox.
        unsafe {
            self.set(
                kVTCompressionPropertyKey_ProfileLevel,
                match recipe.codec {
                    Codec::Hevc => kVTProfileLevel_HEVC_Main_AutoLevel,
                    _ => kVTProfileLevel_H264_High_AutoLevel,
                },
            )?;
            self.set(
                kVTCompressionPropertyKey_ColorPrimaries,
                kCVImageBufferColorPrimaries_ITU_R_709_2,
            )?;
            self.set(
                kVTCompressionPropertyKey_TransferFunction,
                kCVImageBufferTransferFunction_ITU_R_709_2,
            )?;
            self.set(
                kVTCompressionPropertyKey_YCbCrMatrix,
                kCVImageBufferYCbCrMatrix_ITU_R_709_2,
            )?;
            self.set(
                kVTCompressionPropertyKey_AllowFrameReordering,
                CFBoolean::new(false),
            )?;
            self.set(
                kVTCompressionPropertyKey_MaxKeyFrameInterval,
                &CFNumber::new_i32(recipe.key_frame_every),
            )?;
            // Not every encoder knows these two, and without them the video is as good.
            let _ = self.set(kVTCompressionPropertyKey_RealTime, CFBoolean::new(false));
            if recipe.is_fast {
                let key = kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality;
                let _ = self.set(key, CFBoolean::new(true));
            }
        }
        self.set_amount(recipe.amount)
    }

    /// Holds from the next picture on.
    pub fn set_amount(&self, amount: Amount) -> Result<(), MediaError> {
        // SAFETY: constants of VideoToolbox.
        let (bits_key, quality_key) = unsafe {
            (
                kVTCompressionPropertyKey_AverageBitRate,
                kVTCompressionPropertyKey_Quality,
            )
        };
        match amount {
            Amount::Bits(bits) => self.set(bits_key, &CFNumber::new_i64(bits.cast_signed())),
            Amount::Quality(share) => self.set(quality_key, &CFNumber::new_f32(share)),
        }
    }

    fn set(&self, key: &CFString, value: &CFType) -> Result<(), MediaError> {
        // SAFETY: the session is alive, and every caller gives the type its key asks for.
        let status = unsafe { VTSessionSetProperty(&self.session, key, Some(value)) };
        if status == 0 {
            return Ok(());
        }
        tracing::warn!("the encoder refuses {key}: {status}");
        let words = "this Mac's encoder doesn't take these settings";
        Err(MediaError::Unsupported(words.to_owned()))
    }

    /// Blocks while the encoder is full.
    pub fn encode(
        &self,
        picture: &NativePicture,
        shown: CMTime,
        lasts: CMTime,
    ) -> Result<(), MediaError> {
        // SAFETY: the buffer is alive for the call, and VideoToolbox retains it. Nobody writes to it
        // before it has let go: the pool sees who still has it.
        let status = unsafe {
            self.session.encode_frame(
                picture.buffer(),
                shown,
                lasts,
                None,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status == 0 {
            return Ok(());
        }
        Err(failed(status))
    }

    /// Returns when everything has come out.
    pub fn complete(&self) -> Result<(), MediaError> {
        // SAFETY: the session is alive, and an invalid time stands for all pictures.
        let status = unsafe { self.session.complete_frames(kCMTimeInvalid) };
        if status == 0 {
            return Ok(());
        }
        Err(failed(status))
    }
}

impl Drop for Compressor {
    fn drop(&mut self) {
        // SAFETY: the session is alive. Afterwards the callback isn't called again, so its box may
        // go.
        unsafe {
            self.session.complete_frames(kCMTimeInvalid);
            self.session.invalidate();
        }
    }
}

pub(super) fn failed(status: i32) -> MediaError {
    MediaError::Encoder(trouble::told("the video encoder of macOS stopped", status))
}

/// Standard stays under the size of High, which x264 makes. VMAF is 89 to 97.
fn constant_quality(quality: Quality) -> f32 {
    match quality {
        Quality::Draft => 0.55,
        Quality::Standard => 0.62,
        Quality::High => 0.74,
    }
}

/// VideoToolbox calls this from a thread of its own, in the order of the pictures.
unsafe extern "C-unwind" fn done(
    results: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // SAFETY: the pointer comes from the box of the compressor, which outlives its callbacks.
    let results = unsafe { &*results.cast::<Sender<Result<Encoded, i32>>>() };
    let result = match NonNull::new(sample) {
        // SAFETY: VideoToolbox keeps the sample alive for the call, and this takes a reference of
        // its own.
        Some(sample) if status == 0 => Ok(Encoded(unsafe { CFRetained::retain(sample) })),
        _ => Err(status),
    };
    let _ = results.send(result);
}
