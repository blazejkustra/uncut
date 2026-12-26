//! The peaks the timeline draws for a sound (D54).

use std::fs;
use std::io;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use uncut_compat::json::{number, stringify};

use crate::cache::{Cached, file_key};
use crate::sound::{PipeSound, SoundSource};
use crate::tools::Tools;
use crate::{Cancel, MediaError};

/// Peaks per second of a waveform file.
const PER_SECOND: f64 = 100.0;
const CHUNK_SAMPLES: usize = 8 * 1024;
/// How much sound a decode that broke off must have reached for its peaks to be kept: the end of
/// a file may be damaged.
const KEPT_SECONDS: f64 = 1.0;

/// The loudest sample of each slice, 0 to 255.
#[derive(Clone, Debug, PartialEq)]
pub struct Peaks {
    pub per_second: f64,
    pub seconds: f64,
    pub values: Vec<u8>,
}

impl Peaks {
    /// Of the text of a waveform file.
    pub fn from_json(text: &[u8]) -> Option<Self> {
        let file: Value = serde_json::from_slice(text).ok()?;
        Some(Self {
            per_second: file["rate"].as_f64().filter(|rate| *rate > 0.0)?,
            seconds: file["seconds"].as_f64()?,
            values: STANDARD.decode(file["peaks"].as_str()?).ok()?,
        })
    }

    /// The text of a waveform file and of the server's answer.
    pub fn to_json(&self) -> String {
        stringify(&json!({
            "version": 1,
            "rate": number(self.per_second),
            "seconds": number(self.seconds),
            "peaks": STANDARD.encode(&self.values),
        }))
    }
}

struct PeakMeter {
    rate: f64,
    per_second: f64,
    loudest: f32,
    /// Samples per channel so far, and the count at which the slice ends.
    samples: u64,
    slice_end: u64,
    values: Vec<u8>,
}

impl PeakMeter {
    fn new(rate: u32, per_second: f64) -> Self {
        let mut meter = Self {
            rate: rate.into(),
            per_second,
            loudest: 0.0,
            samples: 0,
            slice_end: 0,
            values: Vec::new(),
        };
        meter.slice_end = meter.end_of(0);
        meter
    }

    fn end_of(&self, slice: usize) -> u64 {
        let end = ((slice + 1) as f64 * self.rate / self.per_second).round();
        (end as u64).max(self.samples + 1)
    }

    fn push(&mut self, interleaved: &[f32], channels: usize) {
        for sample in interleaved.chunks_exact(channels) {
            for value in sample {
                self.loudest = self.loudest.max(value.abs());
            }
            self.samples += 1;
            if self.samples == self.slice_end {
                self.finish_slice();
            }
        }
    }

    fn finish_slice(&mut self) {
        let value = (f64::from(self.loudest) * 255.0).round().min(255.0);
        self.values.push(value as u8);
        self.loudest = 0.0;
        self.slice_end = self.end_of(self.values.len());
    }

    fn finish(mut self) -> Peaks {
        let slice_start = match self.values.len() {
            0 => 0,
            count => (count as f64 * self.rate / self.per_second).round() as u64,
        };
        if self.samples > slice_start {
            self.finish_slice();
        }
        Peaks {
            per_second: self.per_second,
            seconds: self.samples as f64 / self.rate,
            values: self.values,
        }
    }
}

/// The loudest sample of every channel in each slice. Sound that breaks off after a second keeps
/// what was there.
pub fn peaks(
    sound: &mut dyn SoundSource,
    per_second: f64,
    cancel: &Cancel,
) -> Result<Peaks, MediaError> {
    let info = sound.info();
    let channels = usize::from(info.channels.max(1));
    let mut meter = PeakMeter::new(info.rate, per_second);
    let mut samples = vec![0.0; CHUNK_SAMPLES * channels];
    loop {
        cancel.check()?;
        match sound.read(meter.samples, &mut samples) {
            Ok(0) => return Ok(meter.finish()),
            Ok(count) => meter.push(&samples[..count * channels], channels),
            Err(error) => {
                let is_worth_keeping = meter.samples as f64 >= KEPT_SECONDS * meter.rate;
                return if is_worth_keeping {
                    Ok(meter.finish())
                } else {
                    Err(error)
                };
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Waveform {
    Peaks(Peaks),
    /// The file has no sound. Asking again won't help.
    Silent,
}

/// Decodes the first sound track of a file into the peaks of a waveform file.
pub fn make_waveform(tools: &Tools, path: &Path, cancel: &Cancel) -> Result<Waveform, MediaError> {
    let mut sound = PipeSound::for_waveform(tools, path);
    match peaks(&mut sound, PER_SECOND, cancel) {
        Ok(peaks) if peaks.seconds > 0.0 => Ok(Waveform::Peaks(peaks)),
        Ok(_) => Ok(Waveform::Silent),
        Err(_) if sound.lacks_sound() => Ok(Waveform::Silent),
        Err(error) => Err(error),
    }
}

/// The waveform file of a media, from the project's cache or made now. `None` without sound.
pub fn waveform_json(
    tools: &Tools,
    project: &Path,
    media_id: &str,
    path: &Path,
    cancel: &Cancel,
) -> Result<Option<Vec<u8>>, MediaError> {
    let cached = Cached {
        folder: project.join(".cache").join("waveforms"),
        id: media_id,
        key: &file_key(path)?,
        extension: "json",
    };
    if let Some(text) = cached.read() {
        return Ok(Some(text));
    }
    let Waveform::Peaks(peaks) = make_waveform(tools, path, cancel)? else {
        return Ok(None);
    };
    let text = peaks.to_json().into_bytes();
    // The peaks are good even where they can't be kept, on a full or read-only disk.
    let _ = keep(&cached, &text);
    Ok(Some(text))
}

fn keep(cached: &Cached, text: &[u8]) -> io::Result<()> {
    let temporary = cached.temporary()?;
    let kept = fs::write(&temporary, text).and_then(|()| cached.publish(&temporary));
    if kept.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::SoundInfo;

    struct Samples {
        channels: u16,
        samples: Vec<f32>,
        breaks_off: bool,
    }

    impl SoundSource for Samples {
        fn info(&self) -> SoundInfo {
            SoundInfo {
                rate: 1000,
                channels: self.channels,
                samples: 0,
            }
        }

        fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
            let channels = usize::from(self.channels);
            let rest = &self.samples[at as usize * channels..];
            let count = rest.len().min(into.len()).min(7 * channels);
            if count == 0 && self.breaks_off {
                return Err(MediaError::Decoder("damaged".into()));
            }
            into[..count].copy_from_slice(&rest[..count]);
            Ok(count / channels)
        }
    }

    fn measure(channels: u16, samples: &[f32], breaks_off: bool) -> Result<Peaks, MediaError> {
        let mut sound = Samples {
            channels,
            samples: samples.to_vec(),
            breaks_off,
        };
        peaks(&mut sound, 100.0, &Cancel::default())
    }

    #[test]
    fn each_slice_keeps_its_loudest_sample_of_any_channel() {
        let mut samples = vec![0.0; 50];
        samples[3] = -0.5;
        samples[21] = 1.5;
        samples[49] = 0.25;
        let peaks = measure(2, &samples, false).unwrap();
        assert_eq!(peaks.values, [128, 255, 64]);
        assert_eq!(peaks.seconds, 0.025);
        assert_eq!(
            peaks.to_json(),
            r#"{"version":1,"rate":100,"seconds":0.025,"peaks":"gP9A"}"#
        );
        assert_eq!(Peaks::from_json(peaks.to_json().as_bytes()), Some(peaks));
    }

    #[test]
    fn a_full_last_slice_adds_no_empty_one() {
        assert_eq!(measure(1, &[0.1; 20], false).unwrap().values.len(), 2);
        assert_eq!(measure(1, &[], false).unwrap().values.len(), 0);
    }

    #[test]
    fn sound_that_breaks_off_is_kept_after_a_second() {
        assert_eq!(measure(1, &[0.1; 1000], true).unwrap().seconds, 1.0);
        assert!(measure(1, &[0.1; 999], true).is_err());
    }

    #[test]
    fn a_cancelled_measure_says_so() {
        let cancel = Cancel::default();
        cancel.cancel();
        let mut sound = Samples {
            channels: 1,
            samples: vec![0.0; 10],
            breaks_off: false,
        };
        assert_eq!(
            peaks(&mut sound, 100.0, &cancel),
            Err(MediaError::Cancelled)
        );
    }
}
