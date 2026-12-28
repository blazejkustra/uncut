//! The jobs the queue knows, and what they answer.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tokio::sync::watch;
use uncut_media::Cancel;
use uncut_model::{Media, MediaKind, Project};

use crate::analyzer::Analyzer;
use crate::cache::{Cache, Fingerprint, now};
use crate::transcript::has_old_times;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Video,
    Audio,
    Image,
}

/// A media of a project.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub project: PathBuf,
    pub media: String,
    /// The file itself, from the root.
    pub path: PathBuf,
    pub kind: TargetKind,
    /// As its probe said.
    pub has_sound: Option<bool>,
    pub seconds: Option<f64>,
}

impl Target {
    pub fn of(folder: &Path, project: &Project, media: &Media) -> Self {
        let probe = media.probe.as_ref();
        let frames = probe.and_then(|probe| probe.frames);
        Self {
            project: folder.to_owned(),
            media: media.id.clone(),
            path: folder.join(&media.path),
            kind: match media.kind {
                MediaKind::Video => TargetKind::Video,
                MediaKind::Audio => TargetKind::Audio,
                MediaKind::Image => TargetKind::Image,
            },
            has_sound: probe.and_then(|probe| probe.has_audio),
            seconds: frames.map(|frames| frames / project.canvas.fps),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobPhase {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// What a job does before the analysis itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Downloads the speech model. The progress is that of the download.
    Model,
}

/// A job as people see it.
#[derive(Clone, Debug, PartialEq)]
pub struct AnalysisJob {
    pub id: String,
    pub project: PathBuf,
    pub media: String,
    /// Every media with this content that someone asked about.
    pub media_ids: Vec<String>,
    pub analyzer: Analyzer,
    pub phase: JobPhase,
    pub progress: f64,
    pub waits_for_export: bool,
    pub stage: Option<Stage>,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

impl AnalysisJob {
    fn is_over(&self) -> bool {
        !matches!(self.phase, JobPhase::Queued | JobPhase::Running)
    }
}

/// How a request ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done {
        result: Arc<Value>,
        is_cached: bool,
    },
    /// Why, as a sentence.
    Failed(String),
    Cancelled,
}

/// The answer to a request.
#[derive(Clone, Debug)]
pub struct Requested {
    /// The job that makes the result. None when the answer is there already.
    pub job: Option<AnalysisJob>,
    outcome: watch::Receiver<Option<Outcome>>,
}

impl Requested {
    pub(super) fn settled(outcome: Outcome) -> Self {
        Self {
            job: None,
            outcome: watch::channel(Some(outcome)).1,
        }
    }

    /// The outcome, if the job is over.
    pub fn outcome_now(&self) -> Option<Outcome> {
        self.outcome.borrow().clone()
    }

    /// Waits until the job is over.
    pub async fn outcome(mut self) -> Outcome {
        let ended = self.outcome.wait_for(Option::is_some).await;
        let outcome = ended.ok().and_then(|outcome| outcome.clone());
        outcome.unwrap_or(Outcome::Cancelled)
    }
}

/// What a transcript has to be. Any will do by default.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wish<'a> {
    pub language: Option<&'a str>,
    /// Its words lie on their sound, so one of an older Uncut is made again.
    pub is_placed: bool,
}

/// What someone asks for.
pub(super) struct Wanted<'a> {
    pub target: &'a Target,
    pub analyzer: Analyzer,
    pub wish: Wish<'a>,
    pub fingerprint: Option<&'a Fingerprint>,
}

impl Wanted<'_> {
    /// Whether a cached result is what was wished for.
    pub fn is_answered_by(&self, result: &Value) -> bool {
        if self.analyzer != Analyzer::Transcript || result["hasAudio"] != true {
            return true;
        }
        let is_in_language = |language| result["language"] == language;
        self.wish.language.is_none_or(is_in_language)
            && !(self.wish.is_placed && has_old_times(result))
    }

    fn is_made_by(&self, entry: &Entry) -> bool {
        let target = self.target;
        let is_same_media = entry.target.media == target.media && entry.target.path == target.path;
        let is_same_content = self.fingerprint == Some(entry.cache.fingerprint());
        entry.target.project == target.project
            && entry.job.analyzer == self.analyzer
            && (self.wish.language.is_none() || self.wish.language == entry.language.as_deref())
            && (is_same_media || is_same_content)
    }
}

/// A job that isn't over.
#[derive(Debug)]
pub(super) struct Entry {
    pub job: AnalysisJob,
    pub target: Target,
    pub language: Option<String>,
    pub cache: Cache,
    pub cancel: Cancel,
    pub is_wanted: bool,
    outcome: watch::Sender<Option<Outcome>>,
}

impl Entry {
    pub fn new(job: AnalysisJob, target: Target, language: Option<String>, cache: Cache) -> Self {
        Self {
            job,
            target,
            language,
            cache,
            cancel: Cancel::default(),
            is_wanted: false,
            outcome: watch::channel(None).0,
        }
    }

    pub fn requested(&self) -> Requested {
        Requested {
            job: Some(self.job.clone()),
            outcome: self.outcome.subscribe(),
        }
    }

    pub fn is_waited_for(&self) -> bool {
        self.outcome.receiver_count() > 0
    }

    fn end(mut self, outcome: Outcome) -> AnalysisJob {
        self.job.waits_for_export = false;
        self.job.stage = None;
        self.job.finished_at = Some(now());
        match &outcome {
            Outcome::Done { .. } => {
                self.job.phase = JobPhase::Done;
                self.job.progress = 1.0;
            }
            Outcome::Failed(why) => {
                self.job.phase = JobPhase::Failed;
                self.job.error = Some(why.clone());
            }
            Outcome::Cancelled => self.job.phase = JobPhase::Cancelled,
        }
        self.outcome.send_replace(Some(outcome));
        self.job
    }
}

/// A job in the list, in the order people see them.
#[derive(Debug)]
enum Listed {
    Active(Box<Entry>),
    Over(AnalysisJob),
}

impl Listed {
    fn job(&self) -> &AnalysisJob {
        match self {
            Self::Active(entry) => &entry.job,
            Self::Over(job) => job,
        }
    }

    fn entry(&mut self) -> Option<&mut Entry> {
        match self {
            Self::Active(entry) => Some(entry),
            Self::Over(_) => None,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Entries {
    list: Vec<Listed>,
    pub is_closed: bool,
}

impl Entries {
    pub fn jobs(&self) -> Vec<AnalysisJob> {
        self.list
            .iter()
            .map(|listed| listed.job().clone())
            .collect()
    }

    fn active(&mut self) -> impl Iterator<Item = &mut Entry> {
        self.list.iter_mut().filter_map(Listed::entry)
    }

    /// The job that makes what someone asks for.
    pub fn find(&mut self, wanted: &Wanted) -> Option<&mut Entry> {
        self.active().find(|entry| wanted.is_made_by(entry))
    }

    pub fn running(&mut self, id: &str) -> Option<&mut Entry> {
        self.active()
            .find(|entry| entry.job.id == id && entry.job.phase == JobPhase::Running)
    }

    /// Somebody wants the result of a job whether or not they wait for it.
    pub fn want(&mut self, id: &str) {
        if let Some(entry) = self.active().find(|entry| entry.job.id == id) {
            entry.is_wanted = true;
        }
    }

    pub fn is_running(&self) -> bool {
        let is_running = |listed: &Listed| listed.job().phase == JobPhase::Running;
        self.list.iter().any(is_running)
    }

    /// Puts a job last. Of those that are over the oldest go.
    pub fn add(&mut self, entry: Entry, kept: usize) {
        let list = std::mem::take(&mut self.list);
        let is_over = |listed: &Listed| listed.job().is_over();
        let (over, active): (Vec<_>, Vec<_>) = list.into_iter().partition(is_over);
        let forgotten = over.len().saturating_sub(kept);
        self.list = active;
        self.list.extend(over.into_iter().skip(forgotten));
        self.list.push(Listed::Active(Box::new(entry)));
    }

    /// The first job that may run beside those that do.
    pub fn next_to_run(&mut self, at_once: usize) -> Option<&mut Entry> {
        let running = |listed: &&Listed| listed.job().phase == JobPhase::Running;
        let running: Vec<_> = self.list.iter().filter(running).collect();
        let is_transcript = |job: &AnalysisJob| job.analyzer == Analyzer::Transcript;
        let is_transcribing = running.iter().any(|listed| is_transcript(listed.job()));
        if running.len() >= at_once {
            return None;
        }
        self.active().find(|entry| {
            let is_turn = !(is_transcribing && is_transcript(&entry.job));
            entry.job.phase == JobPhase::Queued && is_turn
        })
    }

    /// Those that run stand still too. Whether a job changed.
    pub fn set_waiting_for_export(&mut self, is_busy: bool) -> bool {
        let mut has_changed = false;
        for entry in self.active() {
            if entry.job.waits_for_export != is_busy {
                entry.job.waits_for_export = is_busy;
                has_changed = true;
            }
        }
        has_changed
    }

    /// Whether a job that waits is over now. One that runs ends by itself.
    pub fn cancel_where(&mut self, is_meant: impl Fn(&Entry) -> bool) -> bool {
        let mut over = Vec::new();
        for entry in self.active().filter(|entry| is_meant(entry)) {
            entry.cancel.cancel();
            if entry.job.phase == JobPhase::Queued {
                over.push(entry.job.id.clone());
            }
        }
        for id in &over {
            self.finish(id, Outcome::Cancelled);
        }
        !over.is_empty()
    }

    pub fn finish(&mut self, id: &str, outcome: Outcome) {
        let list = std::mem::take(&mut self.list);
        let mut outcome = Some(outcome);
        self.list = list
            .into_iter()
            .map(|listed| match listed {
                Listed::Active(entry) if entry.job.id == id => {
                    let outcome = outcome.take().unwrap_or(Outcome::Cancelled);
                    Listed::Over(entry.end(outcome))
                }
                other => other,
            })
            .collect();
    }
}
