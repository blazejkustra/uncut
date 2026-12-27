//! The unsafe edge to CoreMedia and VideoToolbox.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::mpsc::Sender;

use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMSampleTimingInfo, CMTime,
    CMVideoFormatDescriptionCreateFromBigEndianImageDescriptionData,
    kCMBlockBufferAssureMemoryNowFlag, kCMTimeInvalid,
};
use objc2_core_video::{
    CVImageBuffer, kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_64RGBAHalf, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
};
use objc2_video_toolbox::{
    VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionOutputCallbackRecord,
    VTDecompressionSession,
};
use uncut_media::index::{Entry, VideoCodec};
use uncut_media::trouble;
use uncut_media::{ByteSource, MediaError, MediaTime, PixelLayout};

use super::picture::NativePicture;

const MAC_ROMAN: u32 = 0;
/// The session is of no more use: it was invalidated, or its process has gone.
const LOST: [i32; 3] = [-12903, -12911, -12913];

/// What came out for one frame that was asked for.
pub(super) struct Output {
    pub ticket: Ticket,
    pub result: Result<NativePicture, i32>,
}

impl Output {
    pub fn is_session_lost(&self) -> bool {
        self.result
            .as_ref()
            .is_err_and(|status| LOST.contains(status))
    }
}

/// Which frame a decode is for. It travels through VideoToolbox as a pointer that is never
/// followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    pub run: u32,
    pub rank: u32,
}

impl Ticket {
    /// For a frame that others need and nobody sees.
    pub const UNSEEN: u32 = u32::MAX;

    fn into_pointer(self) -> *mut c_void {
        let number = u64::from(self.run) << 32 | u64::from(self.rank);
        ptr::without_provenance_mut(number as usize)
    }

    fn from_pointer(pointer: *mut c_void) -> Self {
        let number = pointer.addr() as u64;
        Self {
            run: (number >> 32) as u32,
            rank: number as u32,
        }
    }
}

pub(super) fn layout_of(entry: &Entry) -> PixelLayout {
    match (entry.has_alpha, entry.bit_depth) {
        (true, _) => PixelLayout::Rgba16Float,
        (false, ..=8) => PixelLayout::Nv12,
        (false, _) => PixelLayout::P010,
    }
}

/// The description of a track's samples as CoreMedia keeps it, and the pixels to ask for.
pub(super) struct Format {
    description: CFRetained<CMFormatDescription>,
    pixel_format: u32,
}

// SAFETY: a format description never changes and is counted atomically.
unsafe impl Send for Format {}

impl Format {
    pub fn new(entry: &Entry) -> Result<Self, MediaError> {
        let mut bytes = entry.bytes.clone();
        // CoreMedia takes HEVC only as `hvc1`. The two differ in where parameter sets may be.
        if entry.codec == VideoCodec::Hevc && bytes.len() > 8 {
            bytes[4..8].copy_from_slice(b"hvc1");
        }
        let mut description = ptr::null();
        // SAFETY: the pointer and the length are those of `bytes`, which outlives the call, and
        // the function only reads them.
        let status = unsafe {
            CMVideoFormatDescriptionCreateFromBigEndianImageDescriptionData(
                None,
                NonNull::from(&mut bytes[0]),
                bytes.len(),
                MAC_ROMAN,
                None,
                NonNull::from(&mut description),
            )
        };
        let description = NonNull::new(description.cast_mut())
            .filter(|_| status == 0)
            .ok_or_else(|| {
                MediaError::Unsupported(trouble::told("macOS doesn't know its format", status))
            })?;
        Ok(Self {
            // SAFETY: a create function gives one reference to its caller.
            description: unsafe { CFRetained::from_raw(description) },
            pixel_format: pixel_format(entry),
        })
    }
}

fn pixel_format(entry: &Entry) -> u32 {
    let is_full_range = entry.frame_colour().is_full_range;
    match (layout_of(entry), is_full_range) {
        (PixelLayout::Rgba16Float, _) => kCVPixelFormatType_64RGBAHalf,
        (PixelLayout::P010, false) => kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
        (PixelLayout::P010, true) => kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
        (_, false) => kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        (_, true) => kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    }
}

/// A running decoder. Dropping it waits for the frames on their way, then ends it.
pub(super) struct Session {
    decoder: CFRetained<VTDecompressionSession>,
    /// What the callback writes to. It must stay where it is as long as the decoder runs.
    _outputs: Box<Option<Sender<Output>>>,
}

// SAFETY: VideoToolbox lets a session be used from any thread, one at a time, and `Session` isn't
// `Sync`.
unsafe impl Send for Session {}

impl Session {
    pub fn new(format: &Format, outputs: Option<Sender<Output>>) -> Result<Self, MediaError> {
        Self::with_size(format, None, outputs)
    }

    pub fn with_size(
        format: &Format,
        size: Option<(u32, u32)>,
        outputs: Option<Sender<Output>>,
    ) -> Result<Self, MediaError> {
        let outputs = Box::new(outputs);
        let callback = VTDecompressionOutputCallbackRecord {
            decompressionOutputCallback: Some(decoded),
            decompressionOutputRefCon: ptr::from_ref(&*outputs).cast_mut().cast(),
        };
        let attributes = attributes(format.pixel_format, size);
        let mut decoder = ptr::null_mut();
        // SAFETY: every reference outlives the call. The record is copied, and what it points to
        // is boxed and dropped only after the session has ended.
        let status = unsafe {
            VTDecompressionSession::create(
                None,
                &format.description,
                None,
                Some(attributes.as_opaque()),
                &callback,
                NonNull::from(&mut decoder),
            )
        };
        let decoder = NonNull::new(decoder)
            .filter(|_| status == 0)
            .ok_or_else(|| MediaError::Unsupported(trouble::told("macOS can't play it", status)))?;
        Ok(Self {
            // SAFETY: a create function gives one reference to its caller.
            decoder: unsafe { CFRetained::from_raw(decoder) },
            _outputs: outputs,
        })
    }

    /// Hands one sample over. Frames that are only needed by others come out as nothing.
    pub fn decode(&self, sample: &Sample, ticket: Ticket, is_shown: bool) -> Result<(), i32> {
        let mut flags = VTDecodeFrameFlags::Frame_EnableAsynchronousDecompression;
        if !is_shown {
            flags |= VTDecodeFrameFlags::Frame_DoNotOutputFrame;
        }
        // SAFETY: the sample is alive for the call and VideoToolbox retains it. The ticket is a
        // number that nobody follows.
        let status = unsafe {
            self.decoder
                .decode_frame(&sample.0, flags, ticket.into_pointer(), ptr::null_mut())
        };
        if status == 0 { Ok(()) } else { Err(status) }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the session is alive. Afterwards the callback isn't called again, so its box may
        // go.
        unsafe {
            self.decoder.wait_for_asynchronous_frames();
            self.decoder.invalidate();
        }
    }
}

/// VideoToolbox calls this from threads of its own.
unsafe extern "C-unwind" fn decoded(
    outputs: *mut c_void,
    ticket: *mut c_void,
    status: i32,
    _: VTDecodeInfoFlags,
    image: *mut CVImageBuffer,
    _: CMTime,
    _: CMTime,
) {
    // SAFETY: the pointer comes from the box of the session, which outlives its callbacks.
    let outputs = unsafe { &*outputs.cast::<Option<Sender<Output>>>() };
    let result = match NonNull::new(image) {
        // SAFETY: VideoToolbox keeps the image alive for the call, and this takes a reference of
        // its own.
        Some(image) if status == 0 => Ok(NativePicture::new(unsafe { CFRetained::retain(image) })),
        _ => Err(status),
    };
    if let Some(outputs) = outputs {
        let ticket = Ticket::from_pointer(ticket);
        let _ = outputs.send(Output { ticket, result });
    }
}

fn attributes(
    pixel_format: u32,
    size: Option<(u32, u32)>,
) -> CFRetained<CFDictionary<CFString, CFType>> {
    let number = |value: u32| CFNumber::new_i32(value as i32);
    let pixel_format = number(pixel_format);
    let surface = CFDictionary::<CFString, CFType>::from_slices(&[], &[]);
    let sides = size.map(|(width, height)| (number(width), number(height)));
    // SAFETY: these are constants of CoreVideo.
    let (mut keys, size_keys) = unsafe {
        (
            vec![
                kCVPixelBufferPixelFormatTypeKey,
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            ],
            [kCVPixelBufferWidthKey, kCVPixelBufferHeightKey],
        )
    };
    let mut values: Vec<&CFType> = vec![&pixel_format, &surface, CFBoolean::new(true)];
    if let Some((width, height)) = &sides {
        keys.extend(size_keys);
        values.extend::<[&CFType; 2]>([width, height]);
    }
    CFDictionary::from_slices(&keys, &values)
}

/// One compressed frame in memory of its own: the file may change or vanish while it is decoded.
pub(super) struct Sample(CFRetained<CMSampleBuffer>);

impl Sample {
    pub fn read(
        bytes: &dyn ByteSource,
        offset: u64,
        size: usize,
        shown: MediaTime,
        format: &Format,
    ) -> Result<Self, MediaError> {
        if size == 0
            || offset
                .checked_add(size as u64)
                .is_none_or(|end| end > bytes.len())
        {
            return Err(MediaError::Unreadable("the file ends too early".into()));
        }
        let block = block_of(size)?;
        if fill(&block, size, bytes, offset)? < size {
            return Err(MediaError::Unreadable("the file ends too early".into()));
        }
        // SAFETY: `kCMTimeInvalid` is a constant, and `CMTime::new` has no conditions.
        let timing = unsafe {
            CMSampleTimingInfo {
                duration: kCMTimeInvalid,
                presentationTimeStamp: CMTime::new(shown.ticks(), shown.scale() as i32),
                decodeTimeStamp: kCMTimeInvalid,
            }
        };
        let mut sample = ptr::null_mut();
        // SAFETY: one timing and one size are given, as the counts say, and everything outlives
        // the call.
        let status = unsafe {
            CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(&format.description),
                1,
                1,
                &timing,
                1,
                &size,
                NonNull::from(&mut sample),
            )
        };
        let sample = created(sample, status)?;
        // SAFETY: a create function gives one reference to its caller.
        Ok(Self(unsafe { CFRetained::from_raw(sample) }))
    }
}

fn block_of(size: usize) -> Result<CFRetained<CMBlockBuffer>, MediaError> {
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
    Ok(unsafe { CFRetained::from_raw(block) })
}

/// Reads the file into a block nobody else has seen yet.
fn fill(
    block: &CMBlockBuffer,
    size: usize,
    bytes: &dyn ByteSource,
    offset: u64,
) -> Result<usize, MediaError> {
    let (mut length, mut address) = (0, ptr::null_mut());
    // SAFETY: the out pointers are valid for the call.
    let status = unsafe { block.data_pointer(0, &mut length, ptr::null_mut(), &mut address) };
    let address = created(address, status)?;
    if length < size {
        return Err(out_of_memory(0));
    }
    // SAFETY: the block has one piece of at least `size` bytes, written here before they are
    // read, and nobody else knows it while this slice lives.
    let contents = unsafe {
        ptr::write_bytes(address.as_ptr(), 0, size);
        std::slice::from_raw_parts_mut(address.as_ptr().cast::<u8>(), size)
    };
    Ok(bytes.read_up_to(offset, contents)?)
}

fn created<T>(pointer: *mut T, status: i32) -> Result<NonNull<T>, MediaError> {
    NonNull::new(pointer)
        .filter(|_| status == 0)
        .ok_or_else(|| out_of_memory(status))
}

fn out_of_memory(status: i32) -> MediaError {
    MediaError::Decoder(trouble::told("macOS has no memory for a picture", status))
}
