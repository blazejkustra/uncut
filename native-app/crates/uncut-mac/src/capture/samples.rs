//! Pictures and sounds as the system hands them over.

use std::ffi::c_void;
use std::mem;
use std::ptr;
use std::slice;

use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{CMBlockBuffer, CMSampleBuffer};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use uncut_media::capture::Shot;

const MOST_CHANNELS: usize = 16;

/// A picture in planes of video range, as cameras and screens send them.
#[derive(Clone)]
pub struct Picture(pub CFRetained<CVPixelBuffer>);

// SAFETY: a pixel buffer is counted atomically, and nobody writes to one that has been given out.
unsafe impl Send for Picture {}
// SAFETY: as above.
unsafe impl Sync for Picture {}

impl Picture {
    /// None for a sample that only says that nothing changed.
    pub fn of(sample: &CMSampleBuffer) -> Option<Self> {
        // SAFETY: the sample is alive.
        unsafe { sample.image_buffer() }.map(Self)
    }

    pub fn size(&self) -> (u32, u32) {
        let width = CVPixelBufferGetWidth(&self.0);
        let height = CVPixelBufferGetHeight(&self.0);
        (width as u32, height as u32)
    }

    /// About that high, in RGBA.
    pub fn small(&self, height: u32) -> Option<Shot> {
        let (from_width, from_height) = self.size();
        let height = height.clamp(1, from_height.max(1));
        let width = (from_width * height).div_ceil(from_height.max(1)).max(1);
        let read = CVPixelBufferLockFlags::ReadOnly;
        // SAFETY: the buffer is alive, and it is unlocked again below.
        if unsafe { CVPixelBufferLockBaseAddress(&self.0, read) } != 0 {
            return None;
        }
        let mut bytes = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            let row = y * from_height / height;
            for x in 0..width {
                let column = x * from_width / width;
                // SAFETY: the planes stay locked, and the place is inside the picture.
                let (luma, blue, red) = unsafe { self.point(column as usize, row as usize) };
                bytes.extend(rgba(luma, blue, red));
            }
        }
        // SAFETY: it was locked above in the same way.
        unsafe { CVPixelBufferUnlockBaseAddress(&self.0, read) };
        Some(Shot {
            width,
            height,
            bytes,
        })
    }

    /// # Safety
    /// The buffer is locked, has two planes, and the place is inside it.
    unsafe fn point(&self, x: usize, y: usize) -> (u8, u8, u8) {
        let luma = CVPixelBufferGetBaseAddressOfPlane(&self.0, 0).cast::<u8>();
        let chroma = CVPixelBufferGetBaseAddressOfPlane(&self.0, 1).cast::<u8>();
        let luma_row = CVPixelBufferGetBytesPerRowOfPlane(&self.0, 0);
        let chroma_row = CVPixelBufferGetBytesPerRowOfPlane(&self.0, 1);
        let pair = y / 2 * chroma_row + x / 2 * 2;
        // SAFETY: as the caller promises.
        unsafe {
            (
                *luma.add(y * luma_row + x),
                *chroma.add(pair),
                *chroma.add(pair + 1),
            )
        }
    }
}

fn rgba(luma: u8, blue: u8, red: u8) -> [u8; 4] {
    let light = (f32::from(luma) - 16.0) * 255.0 / 219.0;
    let (blue, red) = (f32::from(blue) - 128.0, f32::from(red) - 128.0);
    let byte = |value: f32| value.round().clamp(0.0, 255.0) as u8;
    [
        byte(light + 1.7927 * red),
        byte(light - 0.2132 * blue - 0.5329 * red),
        byte(light + 2.1124 * blue),
        255,
    ]
}

#[repr(C)]
struct Buffers {
    count: u32,
    buffers: [AudioBuffer; MOST_CHANNELS],
}

/// The floats of a sound sample in two channels. A single one is heard on both sides.
pub fn sound_of(sample: &CMSampleBuffer) -> Option<Vec<[f32; 2]>> {
    let empty = AudioBuffer {
        mNumberChannels: 0,
        mDataByteSize: 0,
        mData: ptr::null_mut::<c_void>(),
    };
    let mut list = Buffers {
        count: 0,
        buffers: [empty; MOST_CHANNELS],
    };
    let mut block: *mut CMBlockBuffer = ptr::null_mut();
    // SAFETY: `Buffers` begins like an `AudioBufferList` and has room for the size given. The block
    // keeps the memory that the list points to.
    let status = unsafe {
        sample.audio_buffer_list_with_retained_block_buffer(
            ptr::null_mut(),
            ptr::from_mut(&mut list).cast::<AudioBufferList>(),
            mem::size_of::<Buffers>(),
            None,
            None,
            0,
            &raw mut block,
        )
    };
    let block = ptr::NonNull::new(block)?;
    // SAFETY: the call above gives one reference to its caller.
    let _kept = unsafe { CFRetained::from_raw(block) };
    if status != 0 {
        return None;
    }
    let buffers = &list.buffers[..(list.count as usize).min(MOST_CHANNELS)];
    // SAFETY: the sample is made of 32-bit floats, as the devices are asked to send them, and the
    // block is alive.
    let channels = buffers.iter().map(|buffer| unsafe { floats(buffer) });
    Some(two_sides(&channels.collect::<Vec<_>>()))
}

/// The samples of a buffer and how many channels take turns in it.
///
/// # Safety
/// The buffer holds floats and stays alive.
unsafe fn floats(buffer: &AudioBuffer) -> (&[f32], usize) {
    let data = buffer.mData.cast::<f32>();
    if data.is_null() {
        return (&[], 1);
    }
    let count = buffer.mDataByteSize as usize / mem::size_of::<f32>();
    // SAFETY: as the caller promises.
    let samples = unsafe { slice::from_raw_parts(data, count) };
    (samples, buffer.mNumberChannels.max(1) as usize)
}

fn two_sides(buffers: &[(&[f32], usize)]) -> Vec<[f32; 2]> {
    let Some((first, turns)) = buffers.first() else {
        return Vec::new();
    };
    if let (1, Some((second, _))) = (turns, buffers.get(1)) {
        let sides = first.iter().zip(*second);
        return sides.map(|(left, right)| [*left, *right]).collect();
    }
    let sides = first.chunks_exact(*turns);
    let mut sides: Vec<_> = sides
        .map(|sample| [sample[0], sample[1.min(turns - 1)]])
        .collect();
    fill_silent_side(&mut sides);
    sides
}

/// An interface with one microphone plugged in sends a channel of zeros beside it.
fn fill_silent_side(sides: &mut [[f32; 2]]) {
    if sides.iter().all(|[_, right]| *right == 0.0) {
        for side in sides {
            side[1] = side[0];
        }
    }
}

pub fn loudest(samples: &[[f32; 2]]) -> f32 {
    let all = samples.iter().flatten();
    all.fold(0.0, |most, sample| most.max(sample.abs()))
}
