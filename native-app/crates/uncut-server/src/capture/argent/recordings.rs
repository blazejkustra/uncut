//! Recordings of devices, one at a time on each.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, io};

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use uncut_compat::trouble;
use uncut_protocol::{CAPTURE_FOLDER, CaptureDevice};
use uncut_store::folder_in_project;

use super::program::{CANCELLED, Program, Run};
use crate::capture::names::{free_file, stamp};

/// Argent's own limit.
pub(crate) const MOST_SECONDS: f64 = 600.0;
const LONGEST_FLOW: Duration = Duration::from_mins(10);
/// Argent saves a take in the nearest folder that has this one in it.
const OWN_FOLDER: &str = ".argent";
const SCRATCH: &str = ".argent-take-";
/// Older ones were left by a program that was killed.
const SCRATCH_KEPT: Duration = Duration::from_secs(660);
/// Beyond the seconds that were asked for, so that Argent doesn't end a take before Uncut does.
const SPARE_SECONDS: f64 = 5.0;

#[derive(Default)]
pub(super) struct Recordings(Mutex<HashMap<String, Slot>>);

enum Slot {
    Starting,
    Running(Recording),
    Stopping,
}

struct Recording {
    /// Argent runs here.
    scratch: TempDir,
    project: PathBuf,
    /// Without the end of its name.
    name: String,
    since: Instant,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Manner {
    pub shows_touches: bool,
    pub skips_still_parts: bool,
    pub most_seconds: Option<f64>,
    pub name: Option<String>,
}

/// How long a take lasts.
#[derive(Clone, Debug)]
pub(crate) enum Length {
    Seconds(f64),
    /// As long as this flow plays.
    Flow(PathBuf),
}

#[derive(Clone, Debug)]
pub(crate) struct DeviceTake {
    pub path: PathBuf,
    pub seconds: f64,
    pub warning: Option<String>,
}

impl Recordings {
    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn scratch_of(&self, device: &str) -> Option<PathBuf> {
        match self.slots().get(device) {
            Some(Slot::Running(recording)) => Some(recording.scratch.path().to_path_buf()),
            _ => None,
        }
    }

    pub async fn start(
        &self,
        program: &Program,
        device: &CaptureDevice,
        project: &Path,
        manner: &Manner,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let id = device.id.clone();
        if self.slots().contains_key(&id) {
            return Err(format!("{} is being recorded already.", device.name));
        }
        let scratch = scratch(project).map_err(|error| {
            format!("The recording can't be saved: {}.", trouble::reason(&error))
        })?;
        self.slots().insert(id.clone(), Slot::Starting);
        let limit = manner.most_seconds.unwrap_or(MOST_SECONDS);
        let asked = json!({
            "udid": id,
            "timeLimitSeconds": limit.ceil().clamp(1.0, MOST_SECONDS),
            "trimStatic": manner.skips_still_parts,
            "showTouches": manner.shows_touches,
        });
        let run = Run::new(scratch.path(), cancel);
        if let Err(problem) = program.tool("screen-recording-start", &asked, run).await {
            self.slots().remove(&id);
            if cancel.is_cancelled() {
                program.stop_on_its_own(&id, &scratch.keep());
            }
            return Err(problem);
        }
        let name = manner.name.as_deref().map(safe_name);
        let recording = Recording {
            scratch,
            project: project.to_path_buf(),
            name: name.unwrap_or_else(|| format!("{} {}", safe_name(&device.name), stamp())),
            since: Instant::now(),
        };
        self.slots().insert(id, Slot::Running(recording));
        Ok(())
    }

    /// Tried twice. After that a stop on its own is left to finish it, so that nothing keeps
    /// recording a device unseen.
    pub async fn stop(&self, program: &Program, device: &str) -> Result<DeviceTake, String> {
        let recording = match self.slots().insert(device.to_owned(), Slot::Stopping) {
            Some(Slot::Running(recording)) => recording,
            other => {
                let problem = match &other {
                    Some(Slot::Starting) => "That recording is still starting.",
                    Some(_) => "That recording is being stopped already.",
                    None => "That device isn't being recorded.",
                };
                match other {
                    Some(other) => self.slots().insert(device.to_owned(), other),
                    None => self.slots().remove(device),
                };
                return Err(problem.to_owned());
            }
        };
        let asked = json!({ "udid": device });
        let cancel = CancellationToken::new();
        let folder = recording.scratch.path();
        let ask = || program.tool("screen-recording-stop", &asked, Run::new(folder, &cancel));
        let mut answer = ask().await;
        if answer.is_err() {
            answer = ask().await;
        }
        self.slots().remove(device);
        match answer {
            Ok(answer) => recording.take(&answer),
            Err(problem) => {
                program.stop_on_its_own(device, &recording.scratch.keep());
                Err(problem)
            }
        }
    }

    /// Records from start to end. Only a take that went well is kept.
    pub async fn record(
        &self,
        program: &Program,
        device: &CaptureDevice,
        project: &Path,
        length: &Length,
        manner: Manner,
        cancel: &CancellationToken,
    ) -> Result<DeviceTake, String> {
        let most_seconds = match length {
            Length::Seconds(seconds) => Some(seconds + SPARE_SECONDS),
            Length::Flow(_) => None,
        };
        let manner = Manner {
            most_seconds,
            ..manner
        };
        self.start(program, device, project, &manner, cancel)
            .await?;
        let played = match length {
            Length::Seconds(seconds) => tokio::select! {
                () = tokio::time::sleep(Duration::from_secs_f64(*seconds)) => Ok(()),
                () = cancel.cancelled() => Err(CANCELLED.to_owned()),
            },
            Length::Flow(flow) => {
                let folder = self
                    .scratch_of(&device.id)
                    .unwrap_or_else(|| project.to_path_buf());
                play(program, flow, &device.id, &folder, cancel).await
            }
        };
        let stopped = self.stop(program, &device.id).await;
        match (played, stopped) {
            (Ok(()), stopped) => stopped,
            (Err(problem), Ok(take)) => {
                let _ = fs::remove_file(take.path);
                Err(problem)
            }
            (Err(problem), Err(other)) => Err(format!(
                "{problem} (stopping the recording failed too: {other})"
            )),
        }
    }

    pub fn stop_all(&self, program: &Program) {
        for (device, slot) in self.slots().drain() {
            if let Slot::Running(recording) = slot {
                program.stop_on_its_own(&device, &recording.scratch.keep());
            }
        }
    }
}

impl Recording {
    fn take(self, answer: &Value) -> Result<DeviceTake, String> {
        let video = &answer["video"];
        let video = video.as_str().or_else(|| video["path"].as_str());
        let video = video.or_else(|| answer["video"]["hostPath"].as_str());
        let warning = answer["warning"].as_str().map(str::to_owned);
        let video = video.map(PathBuf::from).filter(|video| video.is_file());
        let video = video.ok_or_else(|| {
            let why = warning.as_deref().map(|why| format!(" ({why})"));
            format!(
                "Argent didn't hand over the recording{}.",
                why.unwrap_or_default()
            )
        })?;
        let couldnt = |error: io::Error| {
            format!(
                "The recording couldn't be saved: {}.",
                trouble::reason(&error)
            )
        };
        let folder = folder_in_project(&self.project, CAPTURE_FOLDER).map_err(couldnt)?;
        let path = free_file(&folder, &self.name, "mp4");
        let own = self.scratch.path().canonicalize().map_err(couldnt)?;
        let is_own = video
            .canonicalize()
            .is_ok_and(|video| video.starts_with(own));
        if !is_own || fs::rename(&video, &path).is_err() {
            fs::copy(&video, &path).map_err(couldnt)?;
        }
        let measured = answer["durationMs"].as_f64().map(|length| length / 1000.0);
        Ok(DeviceTake {
            path,
            seconds: measured.unwrap_or_else(|| self.since.elapsed().as_secs_f64()),
            warning,
        })
    }
}

async fn play(
    program: &Program,
    flow: &Path,
    device: &str,
    folder: &Path,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let run = Run {
        longest: LONGEST_FLOW,
        ..Run::new(folder, cancel)
    };
    let flow = flow.display().to_string();
    let arguments = ["flow", "run", &flow, "--device", device, "--json"];
    let played = program.run(&arguments, run).await;
    played
        .map(drop)
        .map_err(|problem| format!("The flow failed: {problem}"))
}

fn scratch(project: &Path) -> io::Result<TempDir> {
    let folder = folder_in_project(project, CAPTURE_FOLDER)?;
    sweep(&folder);
    let scratch = tempfile::Builder::new()
        .prefix(SCRATCH)
        .tempdir_in(folder)?;
    fs::create_dir(scratch.path().join(OWN_FOLDER))?;
    Ok(scratch)
}

fn sweep(folder: &Path) {
    let is_old = |entry: &fs::DirEntry| {
        let changed = entry.metadata().and_then(|data| data.modified());
        let age = changed.map(|changed| SystemTime::now().duration_since(changed));
        matches!(age, Ok(Ok(age)) if age > SCRATCH_KEPT)
    };
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(SCRATCH) && is_old(&entry) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn safe_name(name: &str) -> String {
    let name = name.trim_end_matches(".mp4");
    let is_plain = |sign: char| sign.is_alphanumeric() || " _.-".contains(sign);
    let plain: String = name
        .chars()
        .map(|sign| if is_plain(sign) { sign } else { '-' })
        .collect();
    let plain: String = plain
        .trim_matches([' ', '.', '-'])
        .chars()
        .take(80)
        .collect();
    if plain.is_empty() {
        "Recording".to_owned()
    } else {
        plain
    }
}
