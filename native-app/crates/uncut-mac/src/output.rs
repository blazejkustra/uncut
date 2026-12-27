//! Buffers that the compositor draws into and VideoToolbox encodes from.

use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_video::{
    CVAttachmentMode, CVPixelBuffer, CVPixelBufferPool, kCVImageBufferColorPrimaries_ITU_R_709_2,
    kCVImageBufferColorPrimariesKey, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferTransferFunction_sRGB, kCVImageBufferTransferFunctionKey,
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVImageBufferYCbCrMatrixKey, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferPoolAllocationThresholdKey,
    kCVPixelBufferWidthKey, kCVPixelFormatType_64RGBAHalf,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange, kCVReturnWouldExceedAllocationThreshold,
};
use uncut_media::trouble;
use uncut_media::{Alpha, Colour, Frame, MediaTime, PixelLayout, Pixels, Rotation};
use uncut_render::{Gpu, OutputPool, Planes, RenderError};
use wgpu::SubmissionIndex;

use crate::decode::NativePicture;
use crate::metal::{Purpose, TextureCache};

/// Pictures that are drawn or encoded at the same time.
const PICTURES: i32 = 6;
/// What the compositor writes into YUV planes.
const ENCODED: Colour = Colour {
    primaries: 1,
    transfer: 1,
    matrix: 1,
    is_full_range: false,
};
const BUSY: Duration = Duration::from_micros(500);

struct SurfacePool {
    pool: CFRetained<CVPixelBufferPool>,
    /// Lets `acquire` make no more than so many buffers.
    limit: CFRetained<CFDictionary<CFString, CFType>>,
    cache: TextureCache,
    size: (u32, u32),
    layout: PixelLayout,
}

// SAFETY: a pool may be used from any thread, and the dictionary never changes.
unsafe impl Send for SurfacePool {}

/// Planes in memory that the encoder reads without a copy. For `Nv12`, `P010` and `Rgba16Float`.
pub fn surface_pool(
    gpu: &Gpu,
    size: (u32, u32),
    layout: PixelLayout,
) -> Result<Box<dyn OutputPool>, RenderError> {
    let attributes = buffer_attributes(size, pixel_format(layout)?);
    let mut pool = ptr::null_mut();
    // SAFETY: the dictionary has the types these keys ask for, and the pointer to write to is valid
    // for the call.
    let status = unsafe {
        CVPixelBufferPool::create(
            None,
            None,
            Some(attributes.as_opaque()),
            NonNull::from(&mut pool),
        )
    };
    let pool = NonNull::new(pool)
        .filter(|_| status == 0)
        .ok_or_else(|| refused(status))?;
    Ok(Box::new(SurfacePool {
        // SAFETY: a create function gives one reference to its caller.
        pool: unsafe { CFRetained::from_raw(pool) },
        limit: CFDictionary::from_slices(
            // SAFETY: a constant of CoreVideo.
            &[unsafe { kCVPixelBufferPoolAllocationThresholdKey }],
            &[CFNumber::new_i32(PICTURES).as_ref()],
        ),
        cache: TextureCache::new(gpu)?,
        size,
        layout,
    }))
}

impl OutputPool for SurfacePool {
    fn acquire(&mut self, gpu: &Gpu) -> Result<Planes, RenderError> {
        let buffer = loop {
            if let Some(buffer) = self.free_buffer()? {
                break buffer;
            }
            thread::sleep(BUSY);
        };
        tag(&buffer, self.layout);
        let picture = Arc::new(NativePicture::new(buffer));
        let planes = self
            .cache
            .planes(gpu, &picture, self.layout, Purpose::Draw)?;
        Ok(Planes {
            keep: Some(picture),
            ..planes
        })
    }

    fn finish(
        &mut self,
        gpu: &Gpu,
        planes: Planes,
        drawn: SubmissionIndex,
    ) -> Result<Arc<Frame>, RenderError> {
        gpu.wait(Some(drawn))?;
        let foreign = || RenderError::Unsupported("planes of another pool".to_owned());
        let picture = planes.keep.ok_or_else(foreign)?;
        self.cache.flush();
        let is_rgb = self.layout == PixelLayout::Rgba16Float;
        Ok(Arc::new(Frame {
            start: MediaTime::ZERO,
            end: MediaTime::ZERO,
            size: self.size,
            source_size: self.size,
            rotation: Rotation::None,
            layout: self.layout,
            colour: if is_rgb { Colour::SRGB } else { ENCODED },
            mastering_peak: None,
            alpha: if is_rgb {
                Alpha::Straight
            } else {
                Alpha::Opaque
            },
            pixels: Pixels::Native(picture),
        }))
    }
}

impl SurfacePool {
    /// None while all buffers are in use.
    fn free_buffer(&self) -> Result<Option<CFRetained<CVPixelBuffer>>, RenderError> {
        let mut buffer = ptr::null_mut();
        // SAFETY: the pool is alive, the dictionary holds a number under its key, and the pointer to
        // write to is valid for the call.
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer_with_aux_attributes(
                None,
                &self.pool,
                Some(self.limit.as_opaque()),
                NonNull::from(&mut buffer),
            )
        };
        if status == kCVReturnWouldExceedAllocationThreshold {
            return Ok(None);
        }
        let buffer = NonNull::new(buffer)
            .filter(|_| status == 0)
            .ok_or_else(|| refused(status))?;
        // SAFETY: a create function gives one reference to its caller.
        Ok(Some(unsafe { CFRetained::from_raw(buffer) }))
    }
}

fn pixel_format(layout: PixelLayout) -> Result<u32, RenderError> {
    match layout {
        PixelLayout::Nv12 => Ok(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
        PixelLayout::P010 => Ok(kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange),
        PixelLayout::Rgba16Float => Ok(kCVPixelFormatType_64RGBAHalf),
        other => Err(RenderError::Unsupported(format!("surfaces of {other:?}"))),
    }
}

fn buffer_attributes(
    size: (u32, u32),
    pixel_format: u32,
) -> CFRetained<CFDictionary<CFString, CFType>> {
    let pixel_format = CFNumber::new_i32(pixel_format.cast_signed());
    let width = CFNumber::new_i32(size.0.cast_signed());
    let height = CFNumber::new_i32(size.1.cast_signed());
    let surface = CFDictionary::<CFString, CFType>::empty();
    // SAFETY: constants of CoreVideo.
    let keys = unsafe {
        [
            kCVPixelBufferPixelFormatTypeKey,
            kCVPixelBufferWidthKey,
            kCVPixelBufferHeightKey,
            kCVPixelBufferIOSurfacePropertiesKey,
            kCVPixelBufferMetalCompatibilityKey,
        ]
    };
    let values: [&CFType; 5] = [
        pixel_format.as_ref(),
        width.as_ref(),
        height.as_ref(),
        surface.as_ref(),
        CFBoolean::new(true).as_ref(),
    ];
    CFDictionary::from_slices(&keys, &values)
}

/// Says what the colours of the pixels mean, which encoders write into the file.
fn tag(buffer: &CVPixelBuffer, layout: PixelLayout) {
    // SAFETY: constants of CoreVideo.
    let transfer = unsafe {
        if layout == PixelLayout::Rgba16Float {
            kCVImageBufferTransferFunction_sRGB
        } else {
            kCVImageBufferTransferFunction_ITU_R_709_2
        }
    };
    // SAFETY: constants of CoreVideo.
    let tags = unsafe {
        [
            (
                kCVImageBufferColorPrimariesKey,
                kCVImageBufferColorPrimaries_ITU_R_709_2,
            ),
            (kCVImageBufferTransferFunctionKey, transfer),
            (
                kCVImageBufferYCbCrMatrixKey,
                kCVImageBufferYCbCrMatrix_ITU_R_709_2,
            ),
        ]
    };
    for (key, value) in tags {
        // SAFETY: the buffer is alive, and strings are what these keys ask for.
        unsafe { buffer.set_attachment(key, value.as_ref(), CVAttachmentMode::ShouldPropagate) };
    }
}

fn refused(status: i32) -> RenderError {
    RenderError::Unsupported(trouble::told(
        "macOS has no memory for the pictures",
        status,
    ))
}
