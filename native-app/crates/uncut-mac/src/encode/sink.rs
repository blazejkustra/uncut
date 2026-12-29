//! Pictures and sound into an mp4, with the Mac's encoders.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use objc2_core_foundation::CFRetained;
use objc2_core_media::{CMSampleBuffer, CMTime, kCMTimeZero};
use uncut_media::{EncodeSettings, Frame, FrameSink, MediaError, MediaTime, PixelLayout, Rate};

use super::compressor::{Amount, Compressor, Recipe, failed};
use super::sample::SoundFormat;
use super::writer::{Track, Writer};
use crate::decode::NativePicture;

/// Finished pieces of each track that wait for the writer before the maker of them has to.
const MOST_WAITING: usize = 32;
const BUSY: Duration = Duration::from_micros(500);

pub(super) struct MacSink {
    path: PathBuf,
    rate: Rate,
    /// `None` for a video without sound.
    sound_bitrate: Option<u32>,
    sound_format: SoundFormat,
    compressor: Compressor,
    /// Comes with the first picture, which says what the track holds.
    writer: Option<Writer>,
    pictures: VecDeque<Piece>,
    sound: VecDeque<Piece>,
    /// Samples that have come.
    heard: u64,
    /// Pictures that have come, and when the last one ends.
    seen: u64,
    end: CMTime,
    written: Vec<Written>,
    is_finished: bool,
}

/// A picture that has come out of the encoder.
#[derive(Clone, Copy, Debug)]
pub(super) struct Written {
    pub bytes: usize,
    pub seconds: f64,
}

struct Piece(CFRetained<CMSampleBuffer>);

pub(super) fn time(at: MediaTime) -> CMTime {
    // SAFETY: it has no conditions.
    unsafe { CMTime::new(at.ticks(), at.scale().cast_signed()) }
}

// SAFETY: a sample buffer is counted atomically, and nobody writes to one that has been given out.
unsafe impl Send for Piece {}

impl MacSink {
    pub fn new(settings: &EncodeSettings) -> Result<Self, MediaError> {
        let compressor = Compressor::new(settings)?;
        let mut sink = Self::silent(settings.path.clone(), settings.rate, compressor)?;
        sink.sound_bitrate = settings.sound.then(|| settings.sound_bitrate());
        Ok(sink)
    }

    /// For pictures that come with their own times, counted in parts of a second.
    pub fn timed(
        path: PathBuf,
        size: (u32, u32),
        parts: u32,
        recipe: &Recipe,
    ) -> Result<Self, MediaError> {
        let rate = Rate { num: parts, den: 1 };
        Self::silent(path, rate, Compressor::with(size, recipe)?)
    }

    fn silent(path: PathBuf, rate: Rate, compressor: Compressor) -> Result<Self, MediaError> {
        Ok(Self {
            path,
            rate,
            sound_bitrate: None,
            sound_format: SoundFormat::new()?,
            compressor,
            writer: None,
            pictures: VecDeque::new(),
            sound: VecDeque::new(),
            heard: 0,
            seen: 0,
            // SAFETY: a constant.
            end: unsafe { kCMTimeZero },
            written: Vec::new(),
            is_finished: false,
        })
    }

    /// Until the encoder has given back all it got.
    pub fn wait_for_pictures(&mut self) -> Result<(), MediaError> {
        self.compressor.complete()?;
        self.collect()
    }

    /// The pictures that the encoder gave back since the last call.
    pub fn take_written(&mut self) -> Vec<Written> {
        std::mem::take(&mut self.written)
    }

    /// Holds from the next picture on.
    pub fn set_amount(&self, amount: Amount) -> Result<(), MediaError> {
        self.compressor.set_amount(amount)
    }

    /// The next picture, which shows from one time to another.
    pub fn add(
        &mut self,
        picture: &Arc<Frame>,
        (from, to): (CMTime, CMTime),
    ) -> Result<(), MediaError> {
        let native = NativePicture::of(picture)
            .ok_or_else(|| MediaError::Encoder("the picture isn't a buffer of the Mac".into()))?;
        // SAFETY: both are times that were made from numbers.
        let lasts = unsafe { to.subtract(from) };
        self.compressor.encode(native, from, lasts)?;
        self.seen += 1;
        self.end = to;
        self.work_off()
    }

    fn time_of(&self, picture: u64) -> CMTime {
        let ticks = picture * u64::from(self.rate.den);
        time(MediaTime::new(ticks.cast_signed(), self.rate.num))
    }

    fn collect(&mut self) -> Result<(), MediaError> {
        while let Ok(result) = self.compressor.encoded.try_recv() {
            let encoded = result.map_err(failed)?.0;
            if self.writer.is_none() {
                self.writer = Some(Writer::start(
                    &self.path,
                    &encoded,
                    self.rate,
                    self.sound_bitrate,
                )?);
            }
            // SAFETY: the sample is alive.
            let (bytes, lasts) =
                unsafe { (encoded.total_sample_size(), encoded.duration().seconds()) };
            self.written.push(Written {
                bytes,
                seconds: lasts,
            });
            self.pictures.push_back(Piece(encoded));
        }
        Ok(())
    }

    /// Hands over what the writer takes now. Returns whether it took anything.
    fn pass_on(&mut self) -> Result<bool, MediaError> {
        let Some(writer) = &self.writer else {
            return Ok(false);
        };
        writer.check()?;
        let mut has_moved = false;
        for (track, waiting) in [
            (Track::Pictures, &mut self.pictures),
            (Track::Sound, &mut self.sound),
        ] {
            while !waiting.is_empty() && writer.is_ready_for(track) {
                if let Some(piece) = waiting.pop_front() {
                    writer.append(track, &piece.0)?;
                    has_moved = true;
                }
            }
        }
        Ok(has_moved)
    }

    /// The writer takes neither track much further than the other. One it doesn't take waits for
    /// more of the other, which only the caller can bring: so the writer is behind only when it has
    /// plenty of both.
    fn is_behind(&self) -> bool {
        let is_sound_enough = self.sound_bitrate.is_none() || self.sound.len() > MOST_WAITING;
        self.pictures.len() > MOST_WAITING && is_sound_enough
    }

    /// Hands over what there is, and waits while the writer is behind.
    fn work_off(&mut self) -> Result<(), MediaError> {
        loop {
            self.collect()?;
            let has_moved = self.pass_on()?;
            // Without a writer there is nobody to wait for: it comes with the first picture.
            if self.writer.is_none() || !self.is_behind() {
                return Ok(());
            }
            if !has_moved {
                thread::sleep(BUSY);
            }
        }
    }

    /// The last pictures and samples. A track that has ended lets the other one go on alone.
    fn work_off_to_the_end(&mut self) -> Result<(), MediaError> {
        let (mut has_pictures, mut has_sound) = (true, self.sound_bitrate.is_some());
        while has_pictures || has_sound {
            let has_moved = self.pass_on()?;
            let Some(writer) = &self.writer else {
                return Err(MediaError::Encoder("no picture came out".into()));
            };
            if has_pictures && self.pictures.is_empty() {
                writer.end(Track::Pictures);
                has_pictures = false;
            }
            if has_sound && self.sound.is_empty() {
                writer.end(Track::Sound);
                has_sound = false;
            }
            if !has_moved && (has_pictures || has_sound) {
                thread::sleep(BUSY);
            }
        }
        Ok(())
    }
}

impl FrameSink for MacSink {
    fn layout(&self) -> PixelLayout {
        PixelLayout::Nv12
    }

    fn frame(&mut self, index: u64, picture: Arc<Frame>) -> Result<(), MediaError> {
        if index != self.seen {
            let next = self.seen;
            return Err(MediaError::Encoder(format!(
                "picture {index} came for {next}"
            )));
        }
        self.add(&picture, (self.time_of(index), self.time_of(index + 1)))
    }

    fn sound(&mut self, samples: &[[f32; 2]]) -> Result<(), MediaError> {
        if self.sound_bitrate.is_none() || samples.is_empty() {
            return Ok(());
        }
        let sample = self.sound_format.sample(samples, self.heard)?;
        self.heard += samples.len() as u64;
        self.sound.push_back(Piece(sample));
        self.work_off()
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        self.compressor.complete()?;
        self.collect()?;
        self.work_off_to_the_end()?;
        if let Some(writer) = &self.writer {
            writer.finish(self.end)?;
        }
        self.is_finished = true;
        Ok(())
    }
}

impl Drop for MacSink {
    fn drop(&mut self) {
        if self.is_finished {
            return;
        }
        if let Some(writer) = &self.writer {
            writer.cancel();
        }
        // It may not have got as far as making the file.
        let _ = std::fs::remove_file(&self.path);
    }
}
