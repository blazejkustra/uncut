use std::slice;
use std::sync::Arc;

use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRow, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferIsPlanar,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelFormatType_OneComponent8, kCVPixelFormatType_OneComponent32Float,
};
use uncut_media::{Frame, MediaError, PixelLayout, Pixels, Plane};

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

    fn locked<T>(&self, read: impl FnOnce() -> T) -> Result<T, MediaError> {
        let flags = CVPixelBufferLockFlags::ReadOnly;
        // SAFETY: the buffer is alive, and unlocked below with the same flags.
        if unsafe { CVPixelBufferLockBaseAddress(&self.0, flags) } != 0 {
            return Err(MediaError::Decoder("a picture can't be read".into()));
        }
        let read = read();
        // SAFETY: it was locked above with the same flags.
        unsafe { CVPixelBufferUnlockBaseAddress(&self.0, flags) };
        Ok(read)
    }

    fn copy_planes(&self, frame: &Frame) -> Result<Vec<Plane>, MediaError> {
        let shapes = frame.layout.planes(frame.size);
        let planes = shapes.iter().enumerate().map(|(index, shape)| {
            let (address, stride) = self.plane(index);
            let mut bytes = Vec::with_capacity(shape.bytes() as usize);
            for row in 0..shape.height as usize {
                // SAFETY: the buffer is locked, and has at least `height` rows of `stride` bytes,
                // of which the first `row_bytes` are pixels.
                let row =
                    unsafe { slice::from_raw_parts(address.add(row * stride), shape.row_bytes()) };
                bytes.extend_from_slice(row);
            }
            Plane {
                bytes: Arc::from(bytes),
                stride: shape.row_bytes(),
            }
        });
        self.locked(|| planes.collect())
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

/// The columns and rows of a sketch.
const SKETCH: (usize, usize) = (64, 36);

impl NativePicture {
    /// How bright the picture is at a few places, to tell shots apart.
    pub(crate) fn sketch(&self, frame: &Frame) -> Result<Vec<u8>, MediaError> {
        let shape = frame.layout.planes(frame.size)[0];
        let sample = shape.pixel_bytes as usize;
        // The high byte of a 10-bit sample says as much.
        let inside = usize::from(frame.layout == PixelLayout::P010);
        self.locked(|| {
            let (address, stride) = self.plane(0);
            let at =
                |step: usize, steps: usize, side: u32| (2 * step + 1) * side as usize / (2 * steps);
            let rows = (0..SKETCH.1).map(|row| at(row, SKETCH.1, shape.height));
            let places = rows.flat_map(|row| {
                let columns = (0..SKETCH.0).map(|column| at(column, SKETCH.0, shape.width));
                columns.map(move |column| row * stride + column * sample + inside)
            });
            // SAFETY: the buffer is locked, and each place is inside its rows.
            places.map(|place| unsafe { *address.add(place) }).collect()
        })
    }
}

/// The size and the pixels of a picture with one byte for each.
pub(crate) fn copy_grey(
    buffer: &CFRetained<CVPixelBuffer>,
) -> Result<((u32, u32), Vec<u8>), MediaError> {
    let is_grey = CVPixelBufferGetPixelFormatType(buffer) == kCVPixelFormatType_OneComponent8;
    let is_float =
        CVPixelBufferGetPixelFormatType(buffer) == kCVPixelFormatType_OneComponent32Float;
    if !is_grey && !is_float {
        return Err(MediaError::Decoder("a mask has an unknown format".into()));
    }
    let picture = NativePicture::new(buffer.clone());
    let (width, height) = picture.size();
    let pixels = picture.locked(|| {
        let (address, stride) = picture.plane(0);
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        for row in 0..height as usize {
            // SAFETY: the buffer is locked and has `height` rows of `stride` bytes.
            let start = unsafe { address.add(row * stride) };
            if is_grey {
                // SAFETY: as above, with a byte for each pixel.
                pixels.extend_from_slice(unsafe { slice::from_raw_parts(start, width as usize) });
            } else {
                // SAFETY: as above, with an aligned float for each pixel.
                let levels = unsafe { slice::from_raw_parts(start.cast::<f32>(), width as usize) };
                pixels.extend(levels.iter().map(|level| (level * 255.0 + 0.5) as u8));
            }
        }
        pixels
    })?;
    Ok(((width, height), pixels))
}
