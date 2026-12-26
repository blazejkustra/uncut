use std::path::PathBuf;

use super::scan::SeenClip;
use super::{Asked, Message, Shared, Stage, WaitsFor, warned};
use crate::footage::passages::{speech_passages, words_of};
use crate::queue::{AnalysisJob, Outcome};

/// The transcription of what is left of a project.
pub(super) struct Run {
    folder: PathBuf,
    pub current: Option<String>,
    pub progress: f64,
    pub waits_for: Option<WaitsFor>,
    asked: Option<(SeenClip, Asked)>,
    is_stopping: bool,
}

enum Step {
    Ask(SeenClip),
    Take(SeenClip, Outcome),
    Wait,
    Stop,
}

impl Run {
    pub fn of(folder: PathBuf) -> Self {
        Self {
            folder,
            current: None,
            progress: 0.0,
            waits_for: None,
            asked: None,
            is_stopping: false,
        }
    }

    fn job(&self) -> Option<&str> {
        self.asked.as_ref()?.1.job.as_deref()
    }

    /// Whether the job is the one this run waits for.
    pub fn follow(&mut self, job: &AnalysisJob) -> bool {
        if self.job() != Some(&job.id) {
            return false;
        }
        let is_model = job.stage == Some(Stage::Model);
        self.progress = if is_model { 0.0 } else { job.progress };
        self.waits_for = if is_model {
            Some(WaitsFor::Model)
        } else {
            job.waits_for_export.then_some(WaitsFor::Export)
        };
        true
    }

    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        self.asked.is_some()
    }

    /// Gives the job that has to be cancelled.
    pub fn stop(&mut self) -> Option<String> {
        self.is_stopping = true;
        self.job().map(str::to_owned)
    }
}

impl Shared {
    /// Goes on with the run as far as it can without waiting.
    pub(super) fn advance(&self) {
        loop {
            match self.next_step() {
                Step::Wait => return,
                Step::Stop => return self.end_run(),
                Step::Ask(clip) => self.ask(clip),
                Step::Take(clip, outcome) => {
                    if !self.take(&clip, &outcome) {
                        return self.end_run();
                    }
                }
            }
        }
    }

    fn next_step(&self) -> Step {
        let mut state = self.state();
        let is_closed = state.is_closed;
        let open = state.open.as_ref().map(|open| open.folder.clone());
        let Some(run) = &mut state.run else {
            return Step::Wait;
        };
        if let Some((clip, asked)) = run.asked.take() {
            if let Some(outcome) = (asked.outcome)() {
                run.progress = 0.0;
                run.waits_for = None;
                return Step::Take(clip, outcome);
            }
            run.asked = Some((clip, asked));
            return Step::Wait;
        }
        if is_closed || run.is_stopping || open.as_ref() != Some(&run.folder) {
            return Step::Stop;
        }
        drop(state);
        self.next_clip().map_or(Step::Stop, Step::Ask)
    }

    /// The first clip without a transcript, unless it failed.
    pub(super) fn next_clip(&self) -> Option<SeenClip> {
        let store = self.store();
        let state = self.state();
        let mut left = state.clips.iter().filter(|clip| {
            !state.failed.contains(&clip.fingerprint)
                && !warned(store.is_indexed(&clip.fingerprint))
        });
        left.next().cloned()
    }

    fn ask(&self, clip: SeenClip) {
        if let Some(run) = &mut self.state().run {
            run.current = Some(clip.name.clone());
        }
        self.publish();
        let asked = (self.surroundings.request)(&clip.target);
        let mut state = self.state();
        state.seen_jobs.extend(asked.job.clone());
        let Some(run) = &mut state.run else {
            return;
        };
        run.asked = Some((clip, asked));
        let cancelled = run.is_stopping.then(|| run.stop()).flatten();
        drop(state);
        if let Some(job) = cancelled {
            (self.surroundings.cancel_job)(&job);
        }
    }

    /// Whether the run goes on after it.
    fn take(&self, clip: &SeenClip, outcome: &Outcome) -> bool {
        match outcome {
            Outcome::Done { result, .. } => {
                let passages = speech_passages(&words_of(result));
                let stored = self.store().put_speech(&clip.fingerprint, &passages);
                if let Err(error) = stored {
                    tracing::warn!("the footage run stopped: {error}");
                    return false;
                }
                self.publish_change();
            }
            Outcome::Failed(why) => {
                let mut state = self.state();
                state.failed.insert(clip.fingerprint.clone());
                state.last_failure = Some(why.clone());
                drop(state);
                self.publish();
            }
            Outcome::Cancelled => return false,
        }
        true
    }

    fn end_run(&self) {
        let mut state = self.state();
        let run = state.run.take();
        let open = state.open.as_ref().map(|open| &open.folder);
        let is_elsewhere = run.is_some_and(|run| open != Some(&run.folder));
        drop(state);
        self.publish();
        if is_elsewhere {
            self.send(Message::Scan);
        }
    }
}
