//! The gain that an export would give the open project for a loudness, so that the player can play
//! it as loud.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use uncut_core::flatten_sequences;
use uncut_engine::find_loudness_gain;
use uncut_media::Cancel;
use uncut_media::tools::Tools;
use uncut_protocol::{Answer, MeasureLoudness, MeasuredLoudness, Refusal};

use super::checks::{EMPTY, no_project};
use crate::library::ProjectFiles;
use crate::refusals::of_export as refusal;
use crate::service::{Core, ShownProject};

const NO_FFMPEG: &str = "ffmpeg isn't installed, and Uncut needs it to measure the loudness.";

/// Only the newest question is worked on. It cancels the one before it.
#[derive(Default)]
pub(super) struct Questions(Mutex<Newest>);

#[derive(Default)]
struct Newest {
    asked: u64,
    begun: u64,
    cancel: Cancel,
}

impl Questions {
    pub fn ask(&self) -> u64 {
        let mut newest = self.newest();
        newest.asked += 1;
        newest.asked
    }

    /// None when a newer one has begun already.
    pub fn begin(&self, number: u64) -> Option<Cancel> {
        let mut newest = self.newest();
        if number < newest.begun {
            return None;
        }
        newest.begun = number;
        newest.cancel.cancel();
        newest.cancel = Cancel::default();
        Some(newest.cancel.clone())
    }

    /// Those that were asked so far.
    pub fn cancel(&self) {
        let number = self.ask();
        self.begin(number);
    }

    /// For good.
    pub fn stop(&self) {
        let mut newest = self.newest();
        newest.begun = u64::MAX;
        newest.cancel.cancel();
    }

    fn newest(&self) -> MutexGuard<'_, Newest> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Uses the levels of sounds that are known already, as the player does. Nothing is analysed.
pub(crate) fn measure_loudness(
    core: &Arc<Core>,
    asked: MeasureLoudness,
) -> Answer<MeasuredLoudness> {
    let exports = Arc::clone(&core.exports);
    let number = exports.loudness.ask();
    core.with_project(no_project, move |open| {
        if exports.tools.ffmpeg().is_err() {
            return Err(refusal("no-ffmpeg", NO_FFMPEG));
        }
        match exports.loudness.begin(number) {
            Some(cancel) => measure(&open, &exports.tools, asked.target_lufs, &cancel),
            None => Ok(cancelled()),
        }
    })
}

fn measure(
    open: &ShownProject,
    tools: &Tools,
    target_lufs: f64,
    cancel: &Cancel,
) -> Result<MeasuredLoudness, Refusal> {
    let project = flatten_sequences(&open.project).unwrap_or_else(|_| Arc::clone(&open.project));
    if project.tracks.iter().all(|track| track.items.is_empty()) {
        return Err(refusal("empty", EMPTY));
    }
    let files = Arc::new(ProjectFiles::new(&open.folder, &project));
    let found = find_loudness_gain(tools, files, &project, target_lufs, cancel);
    if cancel.is_cancelled() {
        return Ok(cancelled());
    }
    let gain = found.map_err(|error| {
        let message = format!("The loudness couldn't be measured: {error}.");
        refusal("empty", message)
    })?;
    Ok(MeasuredLoudness {
        gain_db: gain.map(|gain| gain.gain_db),
        lufs: gain.map(|gain| gain.mix_lufs),
        cancelled: None,
    })
}

fn cancelled() -> MeasuredLoudness {
    MeasuredLoudness {
        cancelled: Some(true),
        ..MeasuredLoudness::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_question_ends_the_one_before_it() {
        let questions = Questions::default();
        let (first, second) = (questions.ask(), questions.ask());
        let first = questions.begin(first).unwrap();
        assert!(!first.is_cancelled());
        let second = questions.begin(second).unwrap();
        assert!(first.is_cancelled() && !second.is_cancelled());
        questions.stop();
        assert!(second.is_cancelled());
        assert!(questions.begin(questions.ask()).is_none());
    }

    #[test]
    fn an_older_question_doesnt_begin_after_a_newer_one() {
        let questions = Questions::default();
        let (first, second) = (questions.ask(), questions.ask());
        let second = questions.begin(second).unwrap();
        assert!(questions.begin(first).is_none());
        assert!(!second.is_cancelled());
    }
}
