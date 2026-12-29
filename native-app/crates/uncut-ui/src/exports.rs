//! The exports of the server: they go on when the sheet that started them is closed.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui::{AppContext as _, Context, Entity, SharedString, Window};
use tokio::sync::mpsc;
use uncut_protocol::{
    Answer, Client, Export, ExportAt, ExportCancel, ExportJob, ExportJobs, ExportMeasure,
    ExportPhase, ExportStart, ExportStarted, ExportStepKind, ExportStopMeasuring, MeasuredExport,
    Nothing, ServerHello, ServerInfo, Subscription, call, subscribe,
};

use crate::away::{self, Away};
use crate::dock_progress;
use crate::parts::{Popups, Toast};
use crate::preferences::{prefer, preferences};
use crate::session::Session;

pub struct Exports {
    client: Arc<dyn Client>,
    session: Entity<Session>,
    jobs: Vec<ExportJob>,
    /// Finished ones that were cleared away.
    cleared: Vec<String>,
    server: Option<ServerInfo>,
    /// What was asked for, by job, to ask for it again.
    asked: HashMap<String, Export>,
    /// They are written on another computer.
    are_away: bool,
    _updates: Subscription,
}

pub fn is_active(job: &ExportJob) -> bool {
    use ExportPhase::{Preparing, Queued, Rendering};
    matches!(job.phase, Queued | Preparing | Rendering)
}

/// The last part of a path.
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Exports {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<ExportJobs>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(update) = receive.recv().await {
                let Ok(jobs) = update else { break };
                let taken = this.update_in(cx, |this, window, cx| this.take(jobs, window, cx));
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut this = Self {
            client,
            session: session.clone(),
            jobs: Vec::new(),
            cleared: Vec::new(),
            server: None,
            asked: HashMap::new(),
            are_away: away::of(window, cx).is_some(),
            _updates: updates,
        };
        this.greet(cx);
        this
    }

    /// Asks who writes the exports, and where they go.
    pub fn greet(&mut self, cx: &mut Context<Self>) {
        let hello = call::<ServerHello>(&self.client, Nothing {});
        cx.spawn(async move |this, cx| {
            let server = hello.await.ok();
            this.update(cx, |this, _| {
                if server.is_some() {
                    this.server = server;
                }
            })
            .ok();
        })
        .detach();
    }

    fn take(&mut self, jobs: Vec<ExportJob>, window: &mut Window, cx: &mut Context<Self>) {
        for job in &jobs {
            let before = self.jobs.iter().find(|it| it.id == job.id);
            if is_active(job) && before.is_none_or(|it| !is_active(it)) {
                Popups::settle(&job.output, window, cx);
            }
            if before.is_some_and(is_active) && !is_active(job) && self.is_from_here(job, cx) {
                Self::tell(job, window, cx);
            }
        }
        if self.jobs != jobs {
            self.jobs = jobs;
            cx.notify();
            cx.defer(dock_progress::follow);
        }
    }

    fn tell(job: &ExportJob, window: &mut Window, cx: &mut Context<Self>) {
        let name = file_name(&job.output);
        let toast = match job.phase {
            ExportPhase::Done if away::of(window, cx).is_some() => {
                let done = job.clone();
                Toast::new(format!("{name} is ready"))
                    .beside_export("Ready")
                    .action(
                        "Download…",
                        std::rc::Rc::new(move |window, cx| download(&done, window, cx)),
                    )
            }
            ExportPhase::Done => {
                let output = job.output.clone();
                let show = std::rc::Rc::new(move |window: &mut Window, cx: &mut gpui::App| {
                    crate::away::reveal(output.as_ref(), window, cx);
                });
                let saved = Toast::new(format!("{name} is saved")).beside_export("Saved");
                saved.action("Show in Finder", show)
            }
            ExportPhase::Failed => Toast::error(format!("{name} wasn't exported. {}", why(job))),
            _ => return,
        };
        let toast = toast.of_window().about(job.output.clone());
        Popups::toast(toast, window, cx);
    }

    /// Whether this window asked for it, or has its project open.
    fn is_from_here(&self, job: &ExportJob, cx: &gpui::App) -> bool {
        self.asked.contains_key(&job.id) || self.session.read(cx).is_open_at(&job.project_dir)
    }

    /// Those of the open project, oldest first.
    pub fn shown<'a>(&'a self, cx: &'a gpui::App) -> impl Iterator<Item = &'a ExportJob> {
        let open = self.session.read(cx).open();
        let dir = open.map(|open| open.snapshot.dir.as_str());
        self.jobs.iter().filter(move |job| {
            Some(job.project_dir.as_str()) == dir
                && job.phase != ExportPhase::Cancelled
                && !self.cleared.contains(&job.id)
        })
    }

    /// The one of the open project that is being written.
    pub fn current<'a>(&'a self, cx: &'a gpui::App) -> Option<&'a ExportJob> {
        let open = self.session.read(cx).open()?;
        self.running_in(&open.snapshot.dir)
    }

    /// Goes on after the project was closed.
    pub fn running_in(&self, dir: &str) -> Option<&ExportJob> {
        let of_project = self.jobs.iter().filter(move |job| job.project_dir == dir);
        let active = || of_project.clone().filter(|job| is_active(job));
        let writing = active().find(|job| job.phase != ExportPhase::Queued);
        writing.or_else(|| active().next())
    }

    pub fn home(&self) -> Option<&str> {
        self.server.as_ref()?.home.as_deref()
    }

    /// Where exports go until someone chooses another folder.
    pub fn usual_folder(&self) -> Option<&str> {
        self.server.as_ref()?.default_parent_dir.as_deref()
    }

    /// Where the last one went, if that is still there.
    pub fn folder(&self, cx: &gpui::App) -> String {
        let last = preferences(cx).export_folder.as_deref();
        let last = last.filter(|folder| !self.are_away && Path::new(folder).is_dir());
        last.or(self.usual_folder()).unwrap_or_default().to_string()
    }

    pub fn remember(&self, folder: &str, cx: &mut gpui::App) {
        if !self.are_away {
            prefer(cx, |it| it.export_folder = Some(folder.to_string()));
        }
    }

    pub fn all(&self) -> &[ExportJob] {
        &self.jobs
    }

    pub fn start(&self, export: Export, cx: &mut Context<Self>) -> Answer<ExportStarted> {
        let started = call::<ExportStart>(&self.client, export.clone());
        let started = cx.spawn(async move |this, cx| {
            let started = started.await?;
            let job = started.job_id.clone();
            this.update(cx, |this, _| this.asked.insert(job, export))
                .ok();
            Ok(started)
        });
        Box::pin(started)
    }

    /// About how large the file becomes. Takes a few seconds.
    pub fn measure(&self, export: Export) -> Answer<MeasuredExport> {
        call::<ExportMeasure>(&self.client, export)
    }

    pub fn stop_measuring(&self, cx: &gpui::App) {
        let stopped = call::<ExportStopMeasuring>(&self.client, Nothing {});
        cx.background_spawn(async move { stopped.await.ok() })
            .detach();
    }

    pub fn can_repeat(&self, id: &str) -> bool {
        self.asked.contains_key(id)
    }

    /// The same once more, in place of the file it made.
    pub fn repeat(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.asked.get(id) else {
            return;
        };
        let again = Export {
            overwrite: Some(true),
            ..asked.clone()
        };
        self.clear(id, cx);
        let started = self.start(again, cx);
        cx.spawn_in(window, async move |_, cx| {
            if let Err(refusal) = started.await {
                cx.update(|window, cx| Popups::toast(Toast::error(refusal.message), window, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn cancel(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let job_id = id.to_string();
        let cancelled = call::<ExportCancel>(&self.client, ExportAt { job_id });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(refusal) = cancelled.await {
                cx.update(|window, cx| Popups::toast(Toast::error(refusal.message), window, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn clear(&mut self, id: &str, cx: &mut Context<Self>) {
        self.cleared.push(id.to_string());
        cx.notify();
    }
}

/// Brings the video from the other computer that the window works on.
pub fn download(job: &ExportJob, window: &mut Window, cx: &mut gpui::App) {
    if let Some(away) = away::of(window, cx) {
        let name = file_name(&job.output);
        away.update(cx, |away: &mut Away, cx| {
            away.download(&job.id, name, window, cx)
        });
    }
}

fn why(job: &ExportJob) -> &str {
    job.error.as_deref().unwrap_or("Something went wrong.")
}

/// How much of an export is done, 0 to 1. None when that can't be counted.
pub fn part_of(job: &ExportJob) -> Option<f64> {
    match job.phase {
        ExportPhase::Rendering => Some(job.progress.clamp(0.0, 1.0)),
        ExportPhase::Done => Some(1.0),
        ExportPhase::Preparing => {
            let step = job.step.as_ref()?;
            let (done, total) = (step.done?, step.total?);
            (total > 0.0).then(|| (done / total).clamp(0.0, 1.0))
        }
        _ => None,
    }
}

/// "43 %", or what it does before it can be counted.
pub fn short_words(job: &ExportJob) -> SharedString {
    match part_of(job) {
        Some(part) if job.phase == ExportPhase::Rendering => crate::number::percent(part).into(),
        _ if job.phase == ExportPhase::Queued => "Waiting".into(),
        _ => "Preparing".into(),
    }
}

/// "Exporting 43 %", for a row in a list of projects.
pub fn exporting(job: &ExportJob) -> String {
    match job.phase {
        ExportPhase::Rendering => format!("Exporting {}", crate::number::percent(job.progress)),
        _ => "Exporting".to_string(),
    }
}

/// For a place that doesn't say that this is an export.
pub fn status_alone(job: &ExportJob) -> String {
    match job.phase {
        ExportPhase::Rendering => format!("Exporting, {}", status(job)),
        _ => status(job),
    }
}

pub fn status(job: &ExportJob) -> String {
    match job.phase {
        ExportPhase::Queued => "Waits for the export before it".to_string(),
        ExportPhase::Preparing => preparing(job),
        ExportPhase::Rendering => {
            let part = crate::number::percent(job.progress);
            match job.eta_seconds {
                Some(left) => format!("{part}, {} left", about(left)),
                None => part,
            }
        }
        ExportPhase::Done => match job.elapsed_seconds {
            Some(took) => format!("Saved in {}", about(took).trim_start_matches("about ")),
            None => "Saved".to_string(),
        },
        ExportPhase::Failed => why(job).to_string(),
        ExportPhase::Cancelled => "Stopped".to_string(),
    }
}

fn about(seconds: f64) -> String {
    match seconds < 60.0 {
        true => format!("about {} s", seconds.round().max(1.0)),
        false => format!("about {} min", (seconds / 60.0).round()),
    }
}

fn preparing(job: &ExportJob) -> String {
    let Some(step) = &job.step else {
        return "Getting ready".to_string();
    };
    let counted = step.done.zip(step.total).filter(|(_, total)| *total > 0.0);
    let frame = counted.map(|(done, total)| format!(", frame {} of {total}", done.min(total)));
    let next = counted.map(|(done, total)| format!(", {} of {total}", (done + 1.0).min(total)));
    let share = part_of(job).map(|part| format!(", {}", crate::number::percent(part)));
    match step.kind {
        ExportStepKind::Sound => "Measuring the sound".to_string(),
        ExportStepKind::Loudness => "Measuring the loudness".to_string(),
        ExportStepKind::Graphics => format!("Drawing the graphics{}", frame.unwrap_or_default()),
        ExportStepKind::Shaders => {
            format!("Drawing the shader effects{}", frame.unwrap_or_default())
        }
        ExportStepKind::Reverse => format!("Reversing clips{}", next.unwrap_or_default()),
        ExportStepKind::Vision => format!("Removing backgrounds{}", share.unwrap_or_default()),
        ExportStepKind::Faces => format!("Finding faces{}", share.unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn job(change: Value) -> ExportJob {
        let mut job = json!({
            "id": "a", "projectDir": "/p", "name": "a", "output": "/m/Film.mp4",
            "quality": "standard", "loudness": "normal", "phase": "rendering", "progress": 0.0,
            "width": 1920, "height": 1080, "fps": 30, "seconds": 21, "startedAt": "",
        });
        let fields = change.as_object().unwrap().clone();
        job.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(job).unwrap()
    }

    #[test]
    fn an_export_says_how_far_it_is() {
        let writing = job(json!({ "progress": 0.43, "etaSeconds": 12.2 }));
        assert_eq!(status(&writing), "43 %, about 12 s left");
        assert_eq!(short_words(&writing), "43 %");
        let long = job(json!({ "progress": 0.1, "etaSeconds": 190 }));
        assert_eq!(status(&long), "10 %, about 3 min left");
        let step = json!({ "kind": "graphics", "done": 30, "total": 120 });
        let drawing = job(json!({ "phase": "preparing", "step": step }));
        assert_eq!(status(&drawing), "Drawing the graphics, frame 30 of 120");
        assert_eq!(part_of(&drawing), Some(0.25));
        let step = json!({ "kind": "faces", "done": 140, "total": 200 });
        let looking = job(json!({ "phase": "preparing", "step": step }));
        assert_eq!(status(&looking), "Finding faces, 70 %");
        let saved = job(json!({ "phase": "done", "elapsedSeconds": 9 }));
        assert_eq!(status(&saved), "Saved in 9 s");
        let failed = job(json!({ "phase": "failed", "error": "The disk is full." }));
        assert_eq!(status(&failed), "The disk is full.");
    }
}
