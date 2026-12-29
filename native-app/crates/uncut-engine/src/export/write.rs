//! Pictures and sound into an encoder, side by side.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_audio::{BLOCK, FinishedMix, loudness_gain};
use uncut_media::{Cancel, EncodeSettings, Encoder, FrameSink, MediaError};
use uncut_render::{Compositor, OutputPool, Planes};
use wgpu::SubmissionIndex;

use super::edit::Edit;
use super::loudness::of_loudness;
use super::pictures::Pictures;
use super::times::Times;
use super::{ExportProgress, ExportSettings, ExportStep, encoder_for};
use crate::files::Files;
use crate::player::open_sounds;
use crate::{EngineError, MediaLibrary, Platform};

/// Pictures the GPU works on while the next one is prepared.
const IN_FLIGHT: usize = 2;
/// Before this share of the work is done, the time it takes isn't worth telling.
const FIRST_ESTIMATE: f64 = 0.02;

pub(super) struct Job<'a> {
    pub platform: &'a Platform,
    pub library: Arc<dyn MediaLibrary>,
    pub files: Arc<Files>,
    pub settings: &'a ExportSettings,
    pub edit: Edit,
    pub times: Times,
    pub loudness_gain_db: Option<f64>,
    pub cancel: &'a Cancel,
}

impl<'a> Job<'a> {
    pub fn new(
        platform: &'a Platform,
        library: Arc<dyn MediaLibrary>,
        settings: &'a ExportSettings,
        edit: Edit,
        cancel: &'a Cancel,
    ) -> Self {
        Self {
            platform,
            files: Files::new(platform.tools.clone()),
            library,
            settings,
            times: Times::new(edit.frames, edit.heard.project().canvas.fps, settings.fps),
            edit,
            loudness_gain_db: None,
            cancel,
        }
    }

    /// The encoder that was asked for, or the only one there is.
    pub fn encoder(&self) -> Result<Encoder, EngineError> {
        let settings = self.settings;
        let known = encoder_for(&self.platform.encoders, settings.codec, settings.encoder);
        known.ok_or_else(|| {
            let codec = settings.codec.name();
            EngineError::Refused(format!("This ffmpeg can't make {codec} videos."))
        })
    }

    pub fn encode_settings(&self, path: PathBuf, encoder: Encoder) -> EncodeSettings {
        let settings = self.settings;
        EncodeSettings {
            path,
            size: settings.size,
            rate: self.times.rate,
            codec: settings.codec,
            encoder,
            quality: settings.quality,
            bitrate: settings.bitrate,
            alpha: settings.alpha,
            sound: settings.sound,
        }
    }

    pub fn open(&self, settings: &EncodeSettings) -> Result<Box<dyn FrameSink>, EngineError> {
        let mut encoders = self.platform.encoders.iter();
        let wanted = (settings.codec, settings.encoder);
        let able = encoders.find(|encoders| encoders.available().contains(&wanted));
        let able = able.ok_or_else(|| {
            of_encoder(MediaError::Unsupported("there is no such encoder".into()))
        })?;
        able.open(settings).map_err(of_encoder)
    }

    fn mix(&self) -> FinishedMix {
        let files = Arc::clone(&self.files);
        let mut mix = FinishedMix::new(open_sounds(files, Arc::clone(&self.library)));
        mix.set_timeline(
            Arc::clone(&self.edit.heard),
            Arc::clone(&self.edit.measured),
        );
        mix.set_loudness_gain(self.loudness_gain_db.unwrap_or(0.0));
        mix.end_at(Some(self.samples()));
        mix
    }

    fn samples(&self) -> u64 {
        self.times.samples_through(self.times.pictures - 1)
    }

    /// The gain that brings the sound to a loudness. None for silence.
    pub fn find_loudness_gain(&self, target_lufs: f64) -> Result<Option<f64>, EngineError> {
        let sounds = open_sounds(Arc::clone(&self.files), Arc::clone(&self.library));
        let measured = Arc::clone(&self.edit.measured);
        let (heard, length) = (&self.edit.heard, self.samples());
        let gain = loudness_gain(sounds, heard, measured, length, target_lufs, self.cancel);
        Ok(gain.map_err(of_loudness)?.map(|gain| gain.gain_db))
    }

    /// Makes the whole file. Returns what isn't as it should be in it.
    pub fn write(
        &self,
        settings: &EncodeSettings,
        progress: &mut dyn FnMut(ExportProgress),
    ) -> Result<Vec<String>, EngineError> {
        // Before any other program starts: one that inherited the pipes of ours would keep them open.
        let sink = self.open(settings)?;
        let mut writer = Writer::new(self, sink)?;
        let start = Instant::now();
        let total = self.times.pictures;
        for picture in 0..total {
            if self.cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            progress(rendering(picture, total, start.elapsed()));
            writer.add(picture)?;
        }
        progress(rendering(total, total, start.elapsed()));
        writer.finish()
    }
}

pub(super) struct Writer<'a> {
    job: &'a Job<'a>,
    pictures: Pictures<'a>,
    compositor: Compositor,
    output: Box<dyn OutputPool>,
    drawing: VecDeque<Drawing>,
    sound: Sound,
    sink: Box<dyn FrameSink>,
}

struct Drawing {
    /// In the file.
    index: u64,
    planes: Planes,
    drawn: SubmissionIndex,
}

impl<'a> Writer<'a> {
    pub fn new(job: &'a Job<'a>, sink: Box<dyn FrameSink>) -> Result<Self, EngineError> {
        let platform = job.platform;
        let importer = (platform.importer)()?;
        Ok(Self {
            pictures: Pictures::new(
                platform,
                &job.edit.seen,
                &job.library,
                &job.files,
                job.times,
                job.settings.motion_blur,
                job.cancel,
            )?,
            compositor: Compositor::new(Arc::clone(&platform.gpu), importer)?,
            output: (platform.output)(job.settings.size, sink.layout())?,
            drawing: VecDeque::new(),
            sound: Sound::new(job.mix()),
            sink,
            job,
        })
    }

    fn add(&mut self, picture: u64) -> Result<(), EngineError> {
        self.draw(picture, picture)?;
        let samples = self.job.times.samples_through(picture);
        self.sound.write(samples, self.sink.as_mut())
    }

    /// The picture becomes the one at `index` of the file.
    pub fn draw(&mut self, picture: u64, index: u64) -> Result<(), EngineError> {
        let (mut plan, frames) = self.pictures.at(picture, self.job.cancel)?;
        if self.job.settings.alpha {
            plan.background = [0.0; 4];
        }
        while self.drawing.len() >= IN_FLIGHT {
            self.hand_over()?;
        }
        let gpu = &self.job.platform.gpu;
        let planes = self.output.acquire(gpu)?;
        let drawn = self.compositor.compose_planes(&plan, &frames, &planes)?;
        self.drawing.push_back(Drawing {
            index,
            planes,
            drawn,
        });
        Ok(())
    }

    /// Closes the file, and goes on in another one.
    pub fn change_file(&mut self, sink: Box<dyn FrameSink>) -> Result<(), EngineError> {
        self.hand_over_all()?;
        let full = std::mem::replace(&mut self.sink, sink);
        full.finish().map_err(of_encoder)
    }

    fn hand_over_all(&mut self) -> Result<(), EngineError> {
        while !self.drawing.is_empty() {
            self.hand_over()?;
        }
        Ok(())
    }

    /// Gives the oldest picture to the encoder once the GPU is done with it.
    fn hand_over(&mut self) -> Result<(), EngineError> {
        let Some(oldest) = self.drawing.pop_front() else {
            return Ok(());
        };
        let gpu = &self.job.platform.gpu;
        let frame = self.output.finish(gpu, oldest.planes, oldest.drawn)?;
        self.sink.frame(oldest.index, frame).map_err(of_encoder)
    }

    pub fn finish(mut self) -> Result<Vec<String>, EngineError> {
        self.hand_over_all()?;
        self.sink.finish().map_err(of_encoder)?;
        self.sound.check()?;
        Ok(self.pictures.warnings)
    }
}

/// The mix, cut to the length of the pictures.
struct Sound {
    mix: FinishedMix,
    written: u64,
    /// Samples read beyond those.
    rest: Vec<[f32; 2]>,
}

impl Sound {
    fn new(mix: FinishedMix) -> Self {
        Self {
            mix,
            written: 0,
            rest: Vec::new(),
        }
    }

    /// The samples from where it stands to `until`.
    fn write(&mut self, until: u64, sink: &mut dyn FrameSink) -> Result<(), EngineError> {
        let wanted = until.saturating_sub(self.written) as usize;
        while self.rest.len() < wanted {
            let mut block = [[0.0; 2]; BLOCK];
            self.mix.read(&mut block);
            self.rest.extend_from_slice(&block);
        }
        self.check()?;
        sink.sound(&self.rest[..wanted]).map_err(of_encoder)?;
        self.rest.drain(..wanted);
        self.written = until;
        Ok(())
    }

    /// A media whose sound can't be read is silent in the mix, which a video must not be.
    fn check(&mut self) -> Result<(), EngineError> {
        match self.mix.take_errors().into_iter().next() {
            None => Ok(()),
            Some((media, error)) => Err(EngineError::Media {
                media: Some(media),
                error,
            }),
        }
    }
}

fn rendering(done: u64, total: u64, elapsed: Duration) -> ExportProgress {
    let share = done as f64 / total as f64;
    let left = (share > FIRST_ESTIMATE).then(|| elapsed.mul_f64((1.0 - share) / share));
    ExportProgress {
        step: ExportStep::Rendering,
        done,
        total,
        eta: left,
    }
}

fn of_encoder(error: MediaError) -> EngineError {
    match error {
        MediaError::Cancelled => EngineError::Cancelled,
        error => EngineError::Media { media: None, error },
    }
}
