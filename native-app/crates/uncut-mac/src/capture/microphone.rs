use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crossbeam_channel::Sender;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_av_foundation::AVCaptureAudioDataOutput;
use objc2_core_audio_types::kAudioFormatLinearPCM;
use objc2_foundation::{NSDictionary, NSNumber, NSString, ns_string};
use uncut_media::capture::{CaptureProblem, Listen, SOUND_RATE};

use super::Arrival;
use super::devices::{Session, Take};
use super::samples::{Voice, heard, loudest};

pub fn open(id: &str, arrivals: Sender<Arrival>) -> Result<Session, CaptureProblem> {
    start(id, move |arrival| {
        arrivals.try_send(arrival).ok();
    })
}

fn start(
    id: &str,
    tell: impl Fn(Arrival) + Send + Sync + 'static,
) -> Result<Session, CaptureProblem> {
    let voice = Mutex::<Voice>::default();
    let take: Take = Box::new(move |at, sample| {
        let mut voice = voice.lock().unwrap_or_else(PoisonError::into_inner);
        let read = |sample: &_| voice.hear(sample);
        if let Some(arrival) = heard(at, sample, "The sound of the microphone", read) {
            tell(arrival);
        }
    });
    Session::start(id, take, |_, receiver| {
        // SAFETY: the settings are complete and of the types their keys ask for, and the queue is
        // serial.
        unsafe {
            let output = AVCaptureAudioDataOutput::new();
            output.setAudioSettings(Some(&floats()));
            let queue = DispatchQueue::new("uncut.microphone", None);
            output.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(receiver)),
                Some(&queue),
            );
            output.into_super()
        }
    })
}

fn floats() -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys = [
        ns_string!("AVFormatIDKey"),
        ns_string!("AVSampleRateKey"),
        ns_string!("AVLinearPCMBitDepthKey"),
        ns_string!("AVLinearPCMIsFloatKey"),
        ns_string!("AVLinearPCMIsBigEndianKey"),
        ns_string!("AVLinearPCMIsNonInterleaved"),
    ];
    let values = [
        NSNumber::new_u32(kAudioFormatLinearPCM),
        NSNumber::new_f64(SOUND_RATE.into()),
        NSNumber::new_i32(32),
        NSNumber::new_bool(true),
        NSNumber::new_bool(false),
        NSNumber::new_bool(false),
    ];
    let values: [&AnyObject; 6] = values.each_ref().map(|value| value.as_ref());
    NSDictionary::from_slices(&keys, &values)
}

/// The loudest sample since somebody last looked.
#[derive(Clone, Default)]
pub struct Loudest(Arc<AtomicU32>);

impl Loudest {
    pub fn hear(&self, samples: &[[f32; 2]]) {
        let now = loudest(samples).min(1.0);
        // Floats from 0 up are in the same order as their bits.
        self.0.fetch_max(now.to_bits(), Ordering::Relaxed);
    }

    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed))
    }
}

struct Listened {
    loudest: Loudest,
    _session: Session,
}

pub fn listen(id: &str) -> Result<Box<dyn Listen>, CaptureProblem> {
    let loudest = Loudest::default();
    let meter = loudest.clone();
    let session = start(id, move |arrival| {
        if let Arrival::Sound(_, samples) = arrival {
            meter.hear(&samples);
        }
    })?;
    Ok(Box::new(Listened {
        loudest,
        _session: session,
    }))
}

impl Listen for Listened {
    fn level(&self) -> f32 {
        self.loudest.take()
    }
}
