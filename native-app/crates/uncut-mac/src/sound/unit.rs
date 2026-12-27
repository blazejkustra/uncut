use std::ffi::c_void;
use std::ptr::{self, NonNull, null_mut};
use std::slice;

use objc2_audio_toolbox::{
    AURenderCallbackStruct, AudioComponentDescription, AudioComponentFindNext,
    AudioComponentInstanceDispose, AudioComponentInstanceNew, AudioOutputUnitStart,
    AudioOutputUnitStop, AudioUnit, AudioUnitInitialize, AudioUnitRenderActionFlags,
    AudioUnitSetProperty, AudioUnitUninitialize, kAudioUnitManufacturer_Apple,
    kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Input,
    kAudioUnitSubType_DefaultOutput, kAudioUnitType_Output,
};
use objc2_core_audio::AudioConvertHostTimeToNanos;
use objc2_core_audio_types::{
    AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, AudioTimeStampFlags,
    kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked, kAudioFormatLinearPCM,
};
use uncut_audio::{AudioError, HostTime, RATE};

/// Gives the device its sound, on the device's thread.
pub trait Render: Send {
    /// `at_hardware` is when the first sample gets to the device.
    fn render(&mut self, out: &mut [[f32; 2]], at_hardware: HostTime);
}

/// The system's unit that plays 48 kHz stereo on the default output and moves along with it.
pub struct Unit<R: Render> {
    unit: OwnUnit,
    /// The callback's own until the unit is gone.
    render: NonNull<R>,
}

// SAFETY: `render` is only used by the callback, and after that by whoever holds the unit.
unsafe impl<R: Render> Send for Unit<R> {}

impl<R: Render> Unit<R> {
    /// Gives `render` back when it fails.
    pub fn start(render: R) -> Result<Self, (R, AudioError)> {
        let unit = match OwnUnit::new() {
            Ok(unit) => unit,
            Err(error) => return Err((render, error)),
        };
        let playing = Self {
            unit,
            render: NonNull::from(Box::leak(Box::new(render))),
        };
        match playing.play() {
            Ok(()) => Ok(playing),
            Err(error) => Err((playing.stop(), error)),
        }
    }

    fn play(&self) -> Result<(), AudioError> {
        let unit = self.unit.0;
        let callback = AURenderCallbackStruct {
            inputProc: Some(call::<R>),
            inputProcRefCon: self.render.as_ptr().cast(),
        };
        self.unit
            .set(kAudioUnitProperty_StreamFormat, &stereo_float())?;
        self.unit
            .set(kAudioUnitProperty_SetRenderCallback, &callback)?;
        // SAFETY: the unit exists, and what its callback uses lives until it is disposed of.
        unsafe {
            done(AudioUnitInitialize(unit), "AudioUnitInitialize")?;
            done(AudioOutputUnitStart(unit), "AudioOutputUnitStart")
        }
    }

    /// The callback has ended for good when it returns.
    pub fn stop(self) -> R {
        let Self { unit, render } = self;
        drop(unit);
        // SAFETY: it came from a box, and with the unit gone nobody else has it.
        *unsafe { Box::from_raw(render.as_ptr()) }
    }
}

struct OwnUnit(AudioUnit);

impl OwnUnit {
    fn new() -> Result<Self, AudioError> {
        let mut wanted = AudioComponentDescription {
            componentType: kAudioUnitType_Output,
            componentSubType: kAudioUnitSubType_DefaultOutput,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0,
        };
        let mut unit: AudioUnit = null_mut();
        // SAFETY: the description and the place for the unit live through the calls.
        unsafe {
            let component = AudioComponentFindNext(null_mut(), NonNull::from(&mut wanted));
            if component.is_null() {
                return Err(AudioError::NoDevice);
            }
            let made = AudioComponentInstanceNew(component, NonNull::from(&mut unit));
            done(made, "AudioComponentInstanceNew")?;
        }
        Ok(Self(unit))
    }

    fn set<T>(&self, property: u32, value: &T) -> Result<(), AudioError> {
        let size = size_of::<T>() as u32;
        // SAFETY: the value lives through the call, which copies it, and has the size given.
        let status = unsafe {
            AudioUnitSetProperty(
                self.0,
                property,
                kAudioUnitScope_Input,
                0,
                ptr::from_ref(value).cast(),
                size,
            )
        };
        done(status, "AudioUnitSetProperty")
    }
}

impl Drop for OwnUnit {
    fn drop(&mut self) {
        // SAFETY: the unit exists until here. Stopping one that doesn't run does nothing.
        unsafe {
            AudioOutputUnitStop(self.0);
            AudioUnitUninitialize(self.0);
            AudioComponentInstanceDispose(self.0);
        }
    }
}

const REFUSED: &str = "the sound output of this Mac doesn't start";

fn done(status: i32, call: &str) -> Result<(), AudioError> {
    match status {
        0 => Ok(()),
        _ => {
            tracing::warn!("{call} failed with {status}");
            Err(AudioError::Device(REFUSED.to_owned()))
        }
    }
}

fn stereo_float() -> AudioStreamBasicDescription {
    let frame = size_of::<[f32; 2]>() as u32;
    AudioStreamBasicDescription {
        mSampleRate: f64::from(RATE),
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        mBytesPerPacket: frame,
        mFramesPerPacket: 1,
        mBytesPerFrame: frame,
        mChannelsPerFrame: 2,
        mBitsPerChannel: 8 * size_of::<f32>() as u32,
        mReserved: 0,
    }
}

unsafe extern "C-unwind" fn call<R: Render>(
    render: NonNull<c_void>,
    _flags: NonNull<AudioUnitRenderActionFlags>,
    time: NonNull<AudioTimeStamp>,
    _bus: u32,
    count: u32,
    buffers: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the unit calls from one thread at a time with the pointer it was given, which lives
    // longer than it does. The time and the buffers are its own and live through the call.
    let (render, time, buffer) = unsafe {
        (
            render.cast::<R>().as_mut(),
            time.as_ref(),
            (*buffers).mBuffers[0],
        )
    };
    let count = count as usize;
    if buffer.mData.is_null() || (buffer.mDataByteSize as usize) < count * size_of::<[f32; 2]>() {
        return 0;
    }
    // SAFETY: the format asked for has both sides of each sample in the one buffer.
    let out = unsafe { slice::from_raw_parts_mut(buffer.mData.cast::<[f32; 2]>(), count) };
    render.render(out, host_time(time));
    0
}

fn host_time(time: &AudioTimeStamp) -> HostTime {
    if !time.mFlags.contains(AudioTimeStampFlags::HostTimeValid) {
        return HostTime::now();
    }
    // SAFETY: it only calculates.
    HostTime(unsafe { AudioConvertHostTimeToNanos(time.mHostTime) })
}
