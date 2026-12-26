use std::ffi::c_void;
use std::ptr::{NonNull, null};

use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, AudioObjectPropertySelector, AudioObjectSetPropertyData,
    kAudioDevicePropertyBufferFrameSize, kAudioDevicePropertyBufferFrameSizeRange,
    kAudioDevicePropertyLatency, kAudioDevicePropertyNominalSampleRate,
    kAudioDevicePropertySafetyOffset, kAudioDevicePropertyStreams,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyElementMain,
    kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
    kAudioObjectUnknown, kAudioStreamPropertyLatency,
};
use objc2_core_audio_types::AudioValueRange;

/// Buffers a second: 10 ms each.
const BUFFERS: f64 = 100.0;

/// Kinds of values that properties have. All their bits may be anything.
pub trait Plain: Copy + Default {}
impl Plain for u32 {}
impl Plain for f64 {}

/// A property of something the system plays sound with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Property {
    pub of: AudioObjectID,
    pub selector: AudioObjectPropertySelector,
    pub scope: u32,
}

impl Property {
    pub const DEFAULT_OUTPUT: Self = Self {
        of: kAudioObjectSystemObject as AudioObjectID,
        selector: kAudioHardwarePropertyDefaultOutputDevice,
        scope: kAudioObjectPropertyScopeGlobal,
    };

    pub fn address(self) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: self.selector,
            mScope: self.scope,
            mElement: kAudioObjectPropertyElementMain,
        }
    }

    pub fn get<T: Plain>(self) -> Option<T> {
        self.get_all().first().copied()
    }

    /// Empty when it can't be read.
    fn get_all<T: Plain>(self) -> Vec<T> {
        let mut address = self.address();
        let address = NonNull::from(&mut address);
        let mut bytes = 0_u32;
        // SAFETY: the address and the size live through the call, and there is no qualifier.
        let status = unsafe {
            AudioObjectGetPropertyDataSize(self.of, address, 0, null(), NonNull::from(&mut bytes))
        };
        if status != 0 {
            return Vec::new();
        }
        let mut values = vec![T::default(); bytes as usize / size_of::<T>()];
        bytes = size_of_val(values.as_slice()) as u32;
        let Some(into) = NonNull::new(values.as_mut_ptr().cast::<c_void>()) else {
            return Vec::new();
        };
        let size = NonNull::from(&mut bytes);
        // SAFETY: `into` has room for the bytes given, and any bits are a valid `T`.
        let status = unsafe { AudioObjectGetPropertyData(self.of, address, 0, null(), size, into) };
        if status != 0 {
            return Vec::new();
        }
        values.truncate(bytes as usize / size_of::<T>());
        values
    }

    fn set<T: Plain>(self, mut value: T) -> bool {
        let mut address = self.address();
        let address = NonNull::from(&mut address);
        let size = size_of::<T>() as u32;
        let value = NonNull::from(&mut value).cast();
        // SAFETY: the value lives through the call and has the size given.
        unsafe { AudioObjectSetPropertyData(self.of, address, 0, null(), size, value) == 0 }
    }
}

/// How long a sound takes to the speaker, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Delays {
    device: f64,
    stream: f64,
    safety: f64,
    buffer: f64,
}

impl Delays {
    pub fn whole(self) -> f64 {
        self.device + self.stream + self.lead()
    }

    /// From the callback to the hardware.
    pub fn lead(self) -> f64 {
        self.safety + self.buffer
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device(AudioObjectID);

impl Device {
    pub fn default_output() -> Option<Self> {
        let id = Property::DEFAULT_OUTPUT.get()?;
        (id != kAudioObjectUnknown).then_some(Self(id))
    }

    fn output(self, selector: AudioObjectPropertySelector) -> Property {
        Property {
            of: self.0,
            selector,
            scope: kAudioObjectPropertyScopeOutput,
        }
    }

    fn rate(self) -> Property {
        Property {
            scope: kAudioObjectPropertyScopeGlobal,
            ..self.output(kAudioDevicePropertyNominalSampleRate)
        }
    }

    fn stream_latency(self) -> Option<Property> {
        let stream = self.output(kAudioDevicePropertyStreams).get()?;
        Some(Property {
            of: stream,
            selector: kAudioStreamPropertyLatency,
            scope: kAudioObjectPropertyScopeGlobal,
        })
    }

    /// None when it is just going away.
    pub fn delays(self) -> Option<Delays> {
        let rate: f64 = self.rate().get()?;
        let seconds = |property: Option<Property>| {
            let samples = property.and_then(Property::get::<u32>);
            f64::from(samples.unwrap_or(0)) / rate
        };
        (rate > 0.0).then(|| Delays {
            device: seconds(Some(self.output(kAudioDevicePropertyLatency))),
            stream: seconds(self.stream_latency()),
            safety: seconds(Some(self.output(kAudioDevicePropertySafetyOffset))),
            buffer: seconds(Some(self.output(kAudioDevicePropertyBufferFrameSize))),
        })
    }

    /// Asks for a buffer of 10 ms, for this program only.
    pub fn use_short_buffer(self) -> bool {
        let Some(rate) = self.rate().get::<f64>() else {
            return false;
        };
        self.use_buffer((rate / BUFFERS).round())
    }

    pub fn use_buffer(self, samples: f64) -> bool {
        let range = self.output(kAudioDevicePropertyBufferFrameSizeRange);
        let samples = match range.get_all::<f64>()[..] {
            [least, most] if least <= most => samples.clamp(least, most),
            _ => samples,
        };
        self.output(kAudioDevicePropertyBufferFrameSize)
            .set(samples as u32)
    }

    /// Everything its delays depend on.
    pub fn properties(self) -> Vec<Property> {
        let own = [
            kAudioDevicePropertyLatency,
            kAudioDevicePropertySafetyOffset,
            kAudioDevicePropertyBufferFrameSize,
            kAudioDevicePropertyStreams,
        ];
        let mut properties = own.map(|selector| self.output(selector)).to_vec();
        properties.push(self.rate());
        properties.extend(self.stream_latency());
        properties
    }
}

const _: () = assert!(size_of::<AudioValueRange>() == 2 * size_of::<f64>());
