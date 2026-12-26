//! What every analysis needs, and what it says when it can't go on.

use std::time::Duration;

use uncut_media::MediaError;
use uncut_media::tools::{FollowError, Reins, Tools};

/// Why there is no result.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AnalysisError {
    #[error("it was cancelled")]
    Cancelled,
    /// A sentence for whoever asked.
    #[error("{0}")]
    Failed(String),
}

impl AnalysisError {
    pub(crate) fn failed(why: impl Into<String>) -> Self {
        Self::Failed(why.into())
    }
}

impl From<MediaError> for AnalysisError {
    fn from(error: MediaError) -> Self {
        match error {
            MediaError::Cancelled => Self::Cancelled,
            error => Self::failed(error.to_string()),
        }
    }
}

impl From<FollowError> for AnalysisError {
    fn from(error: FollowError) -> Self {
        match error {
            FollowError::Cancelled => Self::Cancelled,
            FollowError::TooLong => Self::failed("The analysis took too long and was stopped."),
            FollowError::Broken(why) => Self::Failed(why),
        }
    }
}

/// An analysis of one file.
pub struct Job<'a> {
    pub tools: &'a Tools,
    /// What stops it. An analysis has a limit of its own too.
    pub reins: Reins,
    /// The length of the file, when it's known.
    pub seconds: Option<f64>,
    /// Hears how much is done, from 0 to 1.
    pub on_progress: &'a mut dyn FnMut(f64),
}

/// No analysis is done before it has a result.
const ALMOST_DONE: f64 = 0.99;

impl Job<'_> {
    pub(crate) fn reins(&self, limit: Duration) -> Reins {
        Reins {
            limit: self.reins.limit.min(limit),
            ..self.reins.clone()
        }
    }

    pub(crate) fn has_reached(&mut self, seconds: f64, length: Option<f64>) {
        if let Some(length) = self.seconds.or(length).filter(|length| *length > 0.0) {
            (self.on_progress)((seconds / length).min(ALMOST_DONE));
        }
    }
}

/// `least`, or four times the length of a long file: some have to be decoded slowly.
pub(crate) fn time_limit(least: Duration, seconds: Option<f64>) -> Duration {
    let length = seconds.unwrap_or_default().max(0.0) * 4.0;
    least.max(Duration::try_from_secs_f64(length).unwrap_or(least))
}
