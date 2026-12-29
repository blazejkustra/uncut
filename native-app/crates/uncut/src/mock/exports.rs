//! Exports that write nothing: they take their time, one after the other, and say how far they are.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use uncut_core::Timeline;
use uncut_model::Project;
use uncut_protocol::{
    Export, ExportCodec, ExportJob, ExportLoudness, ExportPhase, ExportQuality, ExportStarted,
    ExportStep, ExportStepKind, Refusal, Subscription,
};

use super::client::Tell;

const TICK: Duration = Duration::from_millis(100);
const PREPARES: Duration = Duration::from_millis(600);
const FAILS_AT: f64 = 0.4;

#[derive(Clone)]
pub struct Exports {
    state: Arc<Mutex<State>>,
    fails: bool,
}

#[derive(Default)]
struct State {
    jobs: Vec<ExportJob>,
    saved: HashSet<String>,
    listeners: Vec<(u64, Tell)>,
    next: u64,
    is_working: bool,
}

/// How long writing takes, as a part of the film's own length.
fn pace(quality: ExportQuality) -> f64 {
    match quality {
        ExportQuality::Draft => 0.06,
        ExportQuality::Standard => 0.15,
        ExportQuality::High => 0.5,
    }
}

fn target(export: &Export) -> Option<f64> {
    match export.loudness {
        ExportLoudness::Off => None,
        ExportLoudness::Normal => Some(-14.0),
        ExportLoudness::Quiet => Some(-16.0),
        ExportLoudness::Broadcast => Some(-23.0),
        ExportLoudness::Target => export.target_lufs,
    }
}

fn is_over(job: &ExportJob) -> bool {
    use ExportPhase::{Cancelled, Done, Failed};
    matches!(job.phase, Done | Failed | Cancelled)
}

fn end_of(project: &Arc<Project>) -> f64 {
    let timeline = Timeline::new(project);
    let tracks = project.tracks.iter().enumerate();
    let ends = tracks.flat_map(|(index, track)| {
        let starts = timeline.layout().starts(index).to_vec();
        let items = track.items.iter().zip(starts);
        items.map(|(item, start)| start + item.duration)
    });
    ends.fold(0.0, f64::max)
}

fn job_of(id: String, dir: String, project: &Arc<Project>, export: &Export) -> ExportJob {
    let canvas = &project.canvas;
    let range = export.range.clone();
    let frames = range.as_ref().map(|range| range.to - range.from);
    let frames = frames.unwrap_or_else(|| end_of(project));
    let video = export.video.clone().unwrap_or_default();
    let short = canvas.width.min(canvas.height);
    let side = video.short_side.unwrap_or(match export.quality {
        ExportQuality::Draft => 720.0,
        ExportQuality::Standard => 1080.0,
        ExportQuality::High => short,
    });
    let scale = (side / short).min(1.0);
    ExportJob {
        id,
        project_dir: dir,
        name: project.name.clone(),
        output: export.output.clone(),
        quality: export.quality,
        codec: Some(video.codec.unwrap_or(ExportCodec::H264)),
        encoder: video.encoder,
        bitrate_mbps: video.bitrate_mbps,
        alpha: video.alpha,
        loudness: export.loudness,
        target_lufs: target(export),
        phase: ExportPhase::Queued,
        progress: 0.0,
        step: None,
        eta_seconds: None,
        width: (canvas.width * scale / 2.0).round() * 2.0,
        height: (canvas.height * scale / 2.0).round() * 2.0,
        fps: video.fps.unwrap_or(canvas.fps),
        seconds: frames / canvas.fps,
        started_at: String::new(),
        finished_at: None,
        elapsed_seconds: None,
        error: None,
        warnings: None,
        subtitles_file: None,
        more_subtitles_files: None,
        subtitle_track: None,
        burn_captions: export.burn_captions,
        range,
        motion_blur: export.motion_blur,
        review_folder: None,
        agent: None,
    }
}

impl Exports {
    pub fn new(fails: bool) -> Self {
        Self {
            state: Arc::default(),
            fails,
        }
    }

    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn tell(&self) {
        let (jobs, listeners) = self.with(|state| {
            let listeners: Vec<Tell> = state.listeners.iter().map(|it| it.1.clone()).collect();
            (state.jobs.clone(), listeners)
        });
        for tell in listeners {
            tell(Ok(Box::new(jobs.clone())));
        }
    }

    pub fn watch(&self, tell: Tell) -> Subscription {
        let (id, jobs) = self.with(|state| {
            state.next += 1;
            state.listeners.push((state.next, tell.clone()));
            (state.next, state.jobs.clone())
        });
        tell(Ok(Box::new(jobs)));
        let this = self.clone();
        Subscription(Some(Box::new(move || {
            this.with(|state| state.listeners.retain(|(listener, _)| *listener != id));
        })))
    }

    pub fn start(
        &self,
        dir: String,
        project: &Arc<Project>,
        export: Export,
    ) -> Result<ExportStarted, Refusal> {
        let name = export.output.rsplit('/').next().unwrap_or_default();
        let (job_id, must_work) = self.with(|state| {
            let is_same = |job: &ExportJob| job.output == export.output && !is_over(job);
            if state.jobs.iter().any(is_same) {
                let message = format!(
                    "Another export is already saving to {name}. Wait for it, or choose another name."
                );
                return Err(Refusal::new("busy", message));
            }
            if state.saved.contains(&export.output) && export.overwrite != Some(true) {
                let message = format!("{name} already exists in that folder.");
                return Err(Refusal::new("exists", message));
            }
            let id = format!("export-{}", state.jobs.len() + 1);
            state.jobs.push(job_of(id.clone(), dir, project, &export));
            let was_working = std::mem::replace(&mut state.is_working, true);
            Ok((id, !was_working))
        })?;
        self.tell();
        if must_work {
            let this = self.clone();
            thread::spawn(move || this.work());
        }
        Ok(ExportStarted { job_id })
    }

    pub fn cancel(&self, id: &str) -> Result<(), Refusal> {
        self.with(|state| {
            let mut jobs = state.jobs.iter_mut();
            let job = jobs.find(|job| job.id == id && !is_over(job));
            let job = job.ok_or_else(|| Refusal::new("unknown-job", "That export is over."))?;
            job.phase = ExportPhase::Cancelled;
            Ok(())
        })?;
        self.tell();
        Ok(())
    }

    fn work(&self) {
        while let Some(job) = self.next_job() {
            self.write(&job);
        }
    }

    fn next_job(&self) -> Option<ExportJob> {
        self.with(|state| {
            let mut jobs = state.jobs.iter();
            let next = jobs.find(|job| job.phase == ExportPhase::Queued).cloned();
            state.is_working = next.is_some();
            next
        })
    }

    /// False when it was cancelled.
    fn change(&self, id: &str, change: impl FnOnce(&mut ExportJob)) -> bool {
        let goes_on = self.with(|state| {
            let mut jobs = state.jobs.iter_mut();
            let Some(job) = jobs.find(|job| job.id == id && !is_over(job)) else {
                return false;
            };
            change(job);
            true
        });
        if goes_on {
            self.tell();
        }
        goes_on
    }

    fn write(&self, job: &ExportJob) {
        let begun = Instant::now();
        for kind in [ExportStepKind::Sound, ExportStepKind::Loudness] {
            let step = ExportStep {
                kind,
                done: None,
                total: None,
            };
            let goes_on = self.change(&job.id, |job| {
                job.phase = ExportPhase::Preparing;
                job.step = Some(step);
            });
            if !goes_on {
                return;
            }
            thread::sleep(PREPARES / 2);
        }
        let takes = job.seconds * pace(job.quality);
        let written = Instant::now();
        loop {
            let spent = written.elapsed().as_secs_f64();
            let part = (spent / takes).min(1.0);
            if self.fails && part >= FAILS_AT {
                self.change(&job.id, |job| {
                    job.phase = ExportPhase::Failed;
                    job.error =
                        Some("The disk is full. Free some space, then export again.".into());
                });
                return;
            }
            if part >= 1.0 {
                break;
            }
            let goes_on = self.change(&job.id, |job| {
                job.phase = ExportPhase::Rendering;
                job.step = None;
                job.progress = part;
                job.eta_seconds = Some(takes - spent);
            });
            if !goes_on {
                return;
            }
            thread::sleep(TICK);
        }
        self.with(|state| state.saved.insert(job.output.clone()));
        self.change(&job.id, |job| {
            job.phase = ExportPhase::Done;
            job.progress = 1.0;
            job.eta_seconds = None;
            job.elapsed_seconds = Some(begun.elapsed().as_secs_f64().round());
        });
    }
}
