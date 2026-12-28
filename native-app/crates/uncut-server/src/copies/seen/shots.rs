//! Where shots start in the videos that somebody waits for.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use uncut_analysis::scores::shot_starts;
use uncut_analysis::{
    AnalysisError, Analyzer, Job, Outcome, Queue, Target, Wish, cached_result, find_shots,
};
use uncut_core::plan::ShotStarts;
use uncut_core::vision::STEP_SECONDS;
use uncut_media::Cancel;
use uncut_media::tools::Hold;
use uncut_model::{Media, Project};

use super::reins;
use crate::copies::Copies;
use crate::copies::runs::NoCopy;

const LOOKS_EVERY: Duration = Duration::from_millis(100);
/// When this share of a video is asked for, all of it is analysed, which is kept.
const MOST: f64 = 0.4;

/// A part of a video to find the shots of.
pub(super) struct Shots {
    target: Target,
    part: Range<f64>,
}

impl Shots {
    pub fn new(folder: &Path, project: &Project, media: &Media, steps: &Range<u32>) -> Self {
        Self {
            target: Target::of(folder, project, media),
            part: f64::from(steps.start) * STEP_SECONDS..f64::from(steps.end) * STEP_SECONDS,
        }
    }

    pub fn length(&self) -> f64 {
        self.part.end - self.part.start
    }

    fn is_most(&self) -> bool {
        let seconds = self.target.seconds;
        seconds.is_some_and(|seconds| self.length() > seconds * MOST)
    }

    fn known_in(&self, folder: &Path) -> Option<ShotStarts> {
        cached_result(folder, &self.target.path, Analyzer::Video).map(|study| shot_starts(&study))
    }
}

impl Copies {
    /// The queue whose analyses the window shows too.
    pub fn finds_shots_with(&self, queue: Queue) {
        _ = self.analyses.set(queue);
    }

    /// Those that were found before.
    pub(super) fn known_shots(&self, shots: &Shots) -> Option<ShotStarts> {
        let open = self.shown.folder();
        let known = shots.known_in(&shots.target.project);
        known.or_else(|| shots.known_in(&open?))
    }

    /// Blocks until they are found.
    pub(super) fn find_shots(
        &self,
        shots: &Shots,
        cancel: &Cancel,
        hold: &Hold,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<ShotStarts, NoCopy> {
        if let Some(known) = self.known_shots(shots) {
            return Ok(known);
        }
        let queue = self.analyses.get().filter(|_| shots.is_most());
        if let Some((queue, open)) = queue.zip(self.shown.folder()) {
            return find_all(queue, shots, open, cancel, on_progress);
        }
        let mut job = Job {
            tools: &self.tools,
            reins: reins(cancel, hold, shots.length()),
            seconds: None,
            on_progress,
        };
        let found = find_shots(&shots.target.path, shots.part.clone(), &mut job);
        found.map_err(|problem| match problem {
            AnalysisError::Cancelled => NoCopy::Cancelled,
            AnalysisError::Failed(why) => NoCopy::Failed(why),
        })
    }
}

/// Those of the whole video, in the open project's list of analyses.
fn find_all(
    queue: &Queue,
    shots: &Shots,
    open: PathBuf,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(f64),
) -> Result<ShotStarts, NoCopy> {
    let target = Target {
        project: open,
        ..shots.target.clone()
    };
    let before = queue.jobs();
    let requested = queue.request(&target, Analyzer::Video, Wish::default());
    let id = requested.job.as_ref().map(|job| job.id.as_str());
    let is_own = |id: &&str| before.iter().all(|job| job.id != *id);
    loop {
        match requested.outcome_now() {
            Some(Outcome::Done { result, .. }) => return Ok(shot_starts(&result)),
            Some(Outcome::Failed(why)) => return Err(NoCopy::Failed(why)),
            Some(Outcome::Cancelled) => return Err(NoCopy::Cancelled),
            None => {}
        }
        if cancel.is_cancelled() {
            if let Some(id) = id.filter(is_own) {
                queue.cancel(id);
            }
            return Err(NoCopy::Cancelled);
        }
        let jobs = queue.jobs().into_iter();
        let mut own = jobs.filter(|job| Some(job.id.as_str()) == id);
        if let Some(job) = own.next() {
            on_progress(job.progress);
        }
        thread::sleep(LOOKS_EVERY);
    }
}
