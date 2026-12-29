//! What a job does on its thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use uncut_compat::number::round;
use uncut_media::Cancel;
use uncut_media::tools::Reins;

use super::Shared;
use super::entry::{Entry, Outcome, Stage, Target};
use crate::analyzer::Analyzer;
use crate::beats::find_beats;
use crate::cache::{Cache, Fingerprint};
use crate::job::{AnalysisError, Job};
use crate::loudness::measure_loudness;
use crate::transcript::{ANY_LANGUAGE, Listening, NO_WHISPER, Whisper, names_of_brief, transcribe};
use crate::video::study_picture;

/// How often people hear how far a job is.
const REPORT_EVERY: Duration = Duration::from_millis(250);
const INSTALL_FFMPEG: &str = if cfg!(target_os = "macos") {
    "brew install ffmpeg"
} else {
    "sudo apt install ffmpeg"
};

pub(super) struct Work {
    pub id: String,
    analyzer: Analyzer,
    target: Target,
    language: Option<String>,
    cache: Cache,
    cancel: Cancel,
}

impl Work {
    pub fn of(entry: &Entry) -> Self {
        Self {
            id: entry.job.id.clone(),
            analyzer: entry.job.analyzer,
            target: entry.target.clone(),
            language: entry.language.clone(),
            cache: entry.cache.clone(),
            cancel: entry.cancel.clone(),
        }
    }

    pub fn run(&self, shared: &Shared) -> Outcome {
        let made = catch_unwind(AssertUnwindSafe(|| self.make(shared)));
        let made = made.unwrap_or_else(|_| {
            let why = "The analysis stopped unexpectedly.";
            Err(AnalysisError::failed(why))
        });
        match made {
            Ok(result) => Outcome::Done {
                result: Arc::new(result),
                is_cached: false,
            },
            Err(_) if self.cancel.is_cancelled() => Outcome::Cancelled,
            Err(AnalysisError::Cancelled) => Outcome::Cancelled,
            Err(AnalysisError::Failed(why)) => Outcome::Failed(why),
        }
    }

    fn make(&self, shared: &Shared) -> Result<Value, AnalysisError> {
        self.check_ffmpeg(shared)?;
        let listening = if self.analyzer == Analyzer::Transcript {
            Some(self.listening(shared)?)
        } else {
            None
        };
        let mut on_progress = self.reporter(shared, None);
        let mut job = Job {
            tools: &shared.surroundings.tools,
            reins: Reins {
                cancel: self.cancel.clone(),
                hold: shared.hold.clone(),
                limit: Duration::MAX,
            },
            seconds: self.target.seconds,
            on_progress: &mut on_progress,
        };
        let path = &self.target.path;
        let result = match (&listening, self.analyzer) {
            (Some(listening), _) => transcribe(path, listening, &mut job)?,
            (None, Analyzer::Video) => study_picture(path, &mut job)?,
            (None, Analyzer::Beats) => find_beats(path, &mut job)?,
            (None, _) => measure_loudness(path, &mut job)?,
        };
        self.keep(&result)?;
        Ok(result)
    }

    fn check_ffmpeg(&self, shared: &Shared) -> Result<(), AnalysisError> {
        let what = match self.analyzer {
            Analyzer::Transcript => "transcribe",
            Analyzer::Video => "analyse video",
            Analyzer::Loudness | Analyzer::Beats => "analyse sound",
        };
        let ffmpeg = shared.surroundings.tools.ffmpeg();
        ffmpeg.map(|_| ()).map_err(|_| {
            AnalysisError::Failed(format!(
                "ffmpeg isn't installed, and Uncut needs it to {what} ({INSTALL_FFMPEG})."
            ))
        })
    }

    /// Finds whisper and its model, which is downloaded now when it isn't there.
    fn listening(&self, shared: &Shared) -> Result<Listening, AnalysisError> {
        let program: Option<PathBuf> = (shared.surroundings.find_whisper)();
        let program = program.ok_or_else(|| AnalysisError::failed(NO_WHISPER))?;
        let models = &shared.surroundings.models;
        let model = models.selected();
        let mut on_progress = self.reporter(shared, Some(Stage::Model));
        let file = models.ensure(model, &self.cancel, &mut on_progress)?;
        shared.update(&self.id, |job| {
            if job.stage.take().is_some() {
                job.progress = 0.0;
            }
        });
        Ok(Listening {
            whisper: Whisper {
                program,
                model: file,
                model_id: model.id.to_owned(),
            },
            language: self.language.clone().unwrap_or(ANY_LANGUAGE.to_owned()),
            names: names_of_brief(&self.target.project),
        })
    }

    fn reporter(&self, shared: &Shared, stage: Option<Stage>) -> impl FnMut(f64) {
        let mut told: Option<Instant> = None;
        move |done: f64| {
            if told.is_some_and(|told| told.elapsed() < REPORT_EVERY) {
                return;
            }
            told = Some(Instant::now());
            shared.update(&self.id, |job| {
                job.stage = stage;
                job.progress = round(done * 1000.0) / 1000.0;
            });
        }
    }

    /// Writes the result down, if the file is still the one that was analysed. A disk that can't be
    /// written costs another run later, and this result is still good.
    fn keep(&self, result: &Value) -> Result<(), AnalysisError> {
        let now = Fingerprint::of(&self.target.path).ok();
        if now.as_ref() == Some(self.cache.fingerprint()) && !self.cancel.is_cancelled() {
            if let Err(error) = self.cache.write(self.analyzer, result) {
                tracing::warn!("the analysis couldn't be cached: {error}");
            }
            if self.cancel.is_cancelled() {
                self.cache.remove(self.analyzer);
            }
        }
        if self.cancel.is_cancelled() {
            return Err(AnalysisError::Cancelled);
        }
        Ok(())
    }
}
