use std::sync::Arc;

use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRow, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferIsPlanar, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use uncut_media::{Frame, MediaError, Pixels, Plane};

/// A picture of VideoToolbox, in memory the GPU can read. This is what `Pixels::Native` holds.
pub struct NativePicture(CFRetained<CVPixelBuffer>);

// SAFETY: a CVPixelBuffer is retained, released and read from any thread, and nobody writes to one
// that the decoder has given out.
unsafe impl Send for NativePicture {}
// SAFETY: as above.
unsafe impl Sync for NativePicture {}

impl NativePicture {
    pub(crate) fn new(buffer: CFRetained<CVPixelBuffer>) -> Self {
        Self(buffer)
    }

    pub fn buffer(&self) -> &CVPixelBuffer {
        &self.0
    }

    pub fn size(&self) -> (u32, u32) {
        let width = CVPixelBufferGetWidth(&self.0);
        let height = CVPixelBufferGetHeight(&self.0);
        (width as u32, height as u32)
    }

    pub fn of(frame: &Frame) -> Option<&Self> {
        match &frame.pixels {
            Pixels::Native(native) => native.downcast_ref(),
            Pixels::Memory(_) => None,
        }
    }

    /// The same frame with its pixels copied into memory, for whoever has no GPU at hand.
    pub fn to_memory(frame: &Frame) -> Result<Frame, MediaError> {
        let Some(native) = Self::of(frame) else {
            return Ok(frame.clone());
        };
        Ok(Frame {
            pixels: Pixels::Memory(native.copy_planes(frame)?),
            ..frame.clone()
        })
    }

    fn copy_planes(&self, frame: &Frame) -> Result<Vec<Plane>, MediaError> {
        let flags = CVPixelBufferLockFlags::ReadOnly;
        // SAFETY: the buffer is alive, and unlocked below with the same flags.
        if unsafe { CVPixelBufferLockBaseAddress(&self.0, flags) } != 0 {
            return Err(MediaError::Decoder("a picture can't be read".into()));
        }
        let shapes = frame.layout.planes(frame.size);
        let planes = shapes.iter().enumerate().map(|(index, shape)| {
            let (address, stride) = self.plane(index);
            let mut bytes = Vec::with_capacity(shape.bytes() as usize);
            for row in 0..shape.height as usize {
                // SAFETY: the buffer is locked, and has at least `height` rows of `stride` bytes,
                // of which the first `row_bytes` are pixels.
                let row = unsafe {
                    std::slice::from_raw_parts(address.add(row * stride), shape.row_bytes())
                };
                bytes.extend_from_slice(row);
            }
            Plane {
                bytes: Arc::from(bytes),
                stride: shape.row_bytes(),
            }
        });
        let planes = planes.collect();
        // SAFETY: it was locked above with the same flags.
        unsafe { CVPixelBufferUnlockBaseAddress(&self.0, flags) };
        Ok(planes)
    }

    fn plane(&self, index: usize) -> (*const u8, usize) {
        if CVPixelBufferIsPlanar(&self.0) {
            let address = CVPixelBufferGetBaseAddressOfPlane(&self.0, index);
            let stride = CVPixelBufferGetBytesPerRowOfPlane(&self.0, index);
            (address.cast_const().cast(), stride)
        } else {
            let address = CVPixelBufferGetBaseAddress(&self.0);
            (
                address.cast_const().cast(),
                CVPixelBufferGetBytesPerRow(&self.0),
            )
        }
    }
}
