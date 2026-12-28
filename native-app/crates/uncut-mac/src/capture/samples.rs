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
use uncut_media::capture::{CaptureProblem, Shot};

use super::Arrival;

const MOST_CHANNELS: usize = 16;
/// A channel this much quieter than the loudest one (30 dB) has no microphone.
const LEAST_VOICE: f32 = 0.03;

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

/// The bytes that the list of a sample's buffers takes.
fn list_size(sample: &CMSampleBuffer) -> Option<usize> {
    let mut size = 0;
    // SAFETY: the sample is alive, and without a list only the size is written.
    let status = unsafe {
        sample.audio_buffer_list_with_retained_block_buffer(
            &raw mut size,
            ptr::null_mut(),
            0,
            None,
            None,
            0,
            ptr::null_mut(),
        )
    };
    (status == 0).then_some(size)
}

/// `what` is the name of the sound. None for a sample that has no sound in it.
pub fn heard(
    at: f64,
    sample: &CMSampleBuffer,
    what: &str,
    read: impl FnOnce(&CMSampleBuffer) -> Option<Vec<[f32; 2]>>,
) -> Option<Arrival> {
    // SAFETY: the sample is alive.
    if unsafe { sample.num_samples() } == 0 {
        return None;
    }
    let unreadable = || CaptureProblem::Failed(format!("{what} can't be read."));
    Some(match read(sample) {
        Some(samples) => Arrival::Sound(at, samples),
        None => Arrival::Ended(unreadable()),
    })
}

/// The floats of a sound sample in two channels. A single one is heard on both sides.
pub fn sound_of(sample: &CMSampleBuffer) -> Option<Vec<[f32; 2]>> {
    read(sample, two_sides)
}

/// A microphone, whichever of its device's channels it is on. It is heard on both sides.
#[derive(Default)]
pub struct Voice {
    /// The loudest sample of each channel so far.
    peaks: Vec<f32>,
    /// How much of each channel is in the sound now.
    parts: Vec<f32>,
}

impl Voice {
    pub fn hear(&mut self, sample: &CMSampleBuffer) -> Option<Vec<[f32; 2]>> {
        read(sample, |buffers| self.mix(buffers))
    }

    /// The mean of the channels that somebody speaks into. An unused one would only add its hum and
    /// make the others quieter.
    fn mix(&mut self, buffers: &[(&[f32], usize)]) -> Vec<[f32; 2]> {
        let channels = buffers.iter().flat_map(|(samples, turns)| {
            (0..*turns).map(|first| samples.iter().skip(first).step_by(*turns))
        });
        let channels: Vec<_> = channels.collect();
        self.peaks.resize(channels.len(), 0.0);
        for (peak, channel) in self.peaks.iter_mut().zip(&channels) {
            *peak = channel.clone().fold(*peak, |most, it| most.max(it.abs()));
        }
        let least = self.peaks.iter().copied().fold(0.0, f32::max) * LEAST_VOICE;
        let used = self.peaks.iter().filter(|peak| **peak >= least).count();
        let parts = self.peaks.iter().map(|peak| match *peak >= least {
            true => 1.0 / used as f32,
            false => 0.0,
        });
        let parts: Vec<f32> = parts.collect();
        if self.parts.len() != parts.len() {
            self.parts.clone_from(&parts);
        }
        let length = channels.iter().map(ExactSizeIterator::len).min();
        let mut mixed = vec![[0.0; 2]; length.unwrap_or_default()];
        let step = 1.0 / mixed.len().max(1) as f32;
        for (channel, (from, to)) in channels.into_iter().zip(self.parts.iter().zip(&parts)) {
            for (index, (sides, sample)) in mixed.iter_mut().zip(channel).enumerate() {
                let part = from + (to - from) * index as f32 * step;
                *sides = sides.map(|side| side + part * sample);
            }
        }
        self.parts = parts;
        mixed
    }
}

fn read(
    sample: &CMSampleBuffer,
    of: impl FnOnce(&[(&[f32], usize)]) -> Vec<[f32; 2]>,
) -> Option<Vec<[f32; 2]>> {
    // CoreMedia refuses a list of any other size, also a larger one.
    let size = list_size(sample).filter(|size| *size <= mem::size_of::<Buffers>())?;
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
            size,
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
    Some(of(&channels.collect::<Vec<_>>()))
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
    let sides = sides.map(|sample| [sample[0], sample[1.min(turns - 1)]]);
    sides.collect()
}

pub fn loudest(samples: &[[f32; 2]]) -> f32 {
    let all = samples.iter().flatten();
    all.fold(0.0, |most, sample| most.max(sample.abs()))
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;

    use objc2_core_audio_types::{
        AudioStreamBasicDescription, kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved,
        kAudioFormatFlagIsPacked, kAudioFormatLinearPCM,
    };
    use objc2_core_media::{
        CMAudioFormatDescriptionCreate, CMFormatDescription, CMSampleTimingInfo, CMTime,
        kCMTimeInvalid, kCMTimeZero,
    };

    use super::*;
    use crate::encode::sample::SoundFormat;

    const RATE: i32 = 48_000;
    const FLOAT: u32 = mem::size_of::<f32>() as u32;

    fn format_of(channels: u32) -> CFRetained<CMFormatDescription> {
        let mut description = AudioStreamBasicDescription {
            mSampleRate: RATE.into(),
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat
                | kAudioFormatFlagIsPacked
                | kAudioFormatFlagIsNonInterleaved,
            mBytesPerPacket: FLOAT,
            mFramesPerPacket: 1,
            mBytesPerFrame: FLOAT,
            mChannelsPerFrame: channels,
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
        assert_eq!(status, 0);
        // SAFETY: a create function gives one reference to its caller.
        unsafe { CFRetained::from_raw(NonNull::new(format.cast_mut()).unwrap()) }
    }

    fn empty_sample(channels: u32, frames: usize) -> CFRetained<CMSampleBuffer> {
        let format = format_of(channels);
        // SAFETY: the times are constants, and `CMTime::new` has no conditions.
        let timing = unsafe {
            CMSampleTimingInfo {
                duration: CMTime::new(1, RATE),
                presentationTimeStamp: kCMTimeZero,
                decodeTimeStamp: kCMTimeInvalid,
            }
        };
        let size = FLOAT as usize;
        let mut sample = ptr::null_mut();
        // SAFETY: one timing and one size stand for all samples, as the counts say, and everything
        // outlives the call.
        let status = unsafe {
            CMSampleBuffer::create_ready(
                None,
                None,
                Some(&format),
                frames.cast_signed(),
                frames.min(1).cast_signed(),
                &timing,
                frames.min(1).cast_signed(),
                &size,
                NonNull::from(&mut sample),
            )
        };
        assert_eq!(status, 0);
        // SAFETY: a create function gives one reference to its caller.
        unsafe { CFRetained::from_raw(NonNull::new(sample).unwrap()) }
    }

    /// Each channel in a buffer of its own.
    fn separate<const CHANNELS: usize>(channels: [&[f32]; CHANNELS]) -> CFRetained<CMSampleBuffer> {
        let sample = empty_sample(CHANNELS as u32, channels[0].len());
        let mut list = Buffers {
            count: CHANNELS as u32,
            buffers: [AudioBuffer {
                mNumberChannels: 1,
                mDataByteSize: 0,
                mData: ptr::null_mut(),
            }; MOST_CHANNELS],
        };
        for (buffer, channel) in list.buffers.iter_mut().zip(channels) {
            buffer.mDataByteSize = size_of_val(channel) as u32;
            buffer.mData = channel.as_ptr().cast_mut().cast();
        }
        // SAFETY: `Buffers` begins like an `AudioBufferList`, and its floats are copied by the call.
        let status = unsafe {
            sample.set_data_buffer_from_audio_buffer_list(
                None,
                None,
                0,
                NonNull::from(&mut list).cast(),
            )
        };
        assert_eq!(status, 0);
        sample
    }

    #[test]
    fn one_channel_is_heard_on_both_sides() {
        let sample = separate([&[0.25, -0.5, 0.75]]);
        let heard = Some(vec![[0.25; 2], [-0.5; 2], [0.75; 2]]);
        assert_eq!(sound_of(&sample), heard);
        assert_eq!(Voice::default().hear(&sample), heard);
    }

    #[test]
    fn a_sound_that_cannot_be_read_ends_the_take_and_says_so() {
        let unreadable = empty_sample(2, 480);
        let told = heard(1.0, &unreadable, "The sound of the Mac", sound_of);
        let Some(Arrival::Ended(problem)) = told else {
            panic!("it was dropped without a word");
        };
        assert_eq!(problem.to_string(), "The sound of the Mac can't be read.");
        let nothing = empty_sample(2, 0);
        assert!(heard(1.0, &nothing, "The sound of the Mac", sound_of).is_none());
        let silence = separate([&[0.0; 480], &[0.0; 480]]);
        let told = heard(1.0, &silence, "The sound of the Mac", sound_of);
        assert!(matches!(told, Some(Arrival::Sound(..))));
    }

    #[test]
    fn a_sound_on_the_left_alone_stays_there() {
        let sides = [[0.25, 0.0], [0.5, 0.0]];
        let sample = SoundFormat::new().unwrap().sample(&sides, 0).unwrap();
        assert_eq!(sound_of(&sample), Some(sides.to_vec()));
        let heard = Voice::default().hear(&sample);
        assert_eq!(heard, Some(vec![[0.25; 2], [0.5; 2]]));
    }

    /// What a voice becomes that is `parts` as loud in each channel, beside a hum of the preamps.
    fn voice_in<const CHANNELS: usize>(parts: [f32; CHANNELS]) -> f32 {
        const HUM: f32 = 0.001;
        let wave: Vec<f32> = (0..480).map(|at| 0.8 * (at as f32 * 0.1).sin()).collect();
        let channels = parts.map(|part| {
            let samples = wave.iter().enumerate();
            let samples = samples.map(|(at, wave)| part * wave + HUM * (at as f32 * 1.7).cos());
            samples.collect::<Vec<f32>>()
        });
        let heard = Voice::default().hear(&separate(channels.each_ref().map(Vec::as_slice)));
        let heard = heard.unwrap();
        assert!(heard.iter().all(|[left, right]| left == right));
        loudest(&heard)
    }

    #[test]
    fn a_microphone_is_as_loud_on_every_input_and_never_too_loud() {
        for loud in [
            voice_in([1.0]),
            voice_in([1.0, 0.0]),
            voice_in([0.0, 1.0]),
            voice_in([0.0, 0.0, 0.0, 1.0]),
            voice_in([1.0, 1.0]),
        ] {
            assert!((loud - 0.8).abs() < 0.01, "{loud}");
        }
    }

    #[test]
    fn a_second_voice_comes_in_without_a_jump() {
        const LENGTH: usize = 480;
        let mut voice = Voice::default();
        let (steady, silent) = ([0.5; LENGTH], [0.0; LENGTH]);
        voice.hear(&separate([&steady, &silent]));
        let heard = voice.hear(&separate([&steady, &steady])).unwrap();
        let steps = heard.array_windows().map(|[a, b]| (b[0] - a[0]).abs());
        assert!(steps.fold(0.0, f32::max) < 0.01);
    }

    #[test]
    fn channels_that_take_turns_keep_their_sides() {
        let sides = [[0.25, -0.25], [0.5, -0.5], [0.75, -0.75]];
        let sample = SoundFormat::new().unwrap().sample(&sides, 0).unwrap();
        assert_eq!(sound_of(&sample), Some(sides.to_vec()));
    }

    #[test]
    fn separate_channels_keep_their_sides() {
        let sample = separate([&[0.25, 0.5, 0.75], &[-0.25, -0.5, -0.75]]);
        let heard = sound_of(&sample);
        assert_eq!(heard, Some(vec![[0.25, -0.25], [0.5, -0.5], [0.75, -0.75]]));
    }
}
