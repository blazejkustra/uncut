//! A recording of this computer's screen for an agent, without Uncut's window.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, thread};

use indexmap::IndexSet;
use jiff::ZonedDateTime;
use tokio_util::sync::CancellationToken;
use uncut_agent::hosts::ScreenWanted;
use uncut_media::capture::{
    Access, CaptureProblem, Input, Part, Recorder, Right, Source, SourceKind, Take, TakePlan,
    Waits, named,
};
use uncut_protocol::{CAPTURE_FOLDER, MultiPart, SaveMulti, TakeKind};
use uncut_store::folder_in_project;

use super::{MICROPHONE_FILE, forget, note_take};

const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(20);
const STOPPED: &str = "The turn was stopped.";
const NO_SCREEN: &str = "macOS doesn't let the app that runs you record the screen. Tell the user: System Settings, Privacy & Security, Screen & System Audio Recording has a switch for that app (Terminal, for example), and the app has to be started again after it.";
const NO_MICROPHONE: &str = "macOS doesn't let the app that runs you use the microphone. Record without it, or the user records it in Uncut.";

/// The file with the picture, and the name of what is in it. The microphone's file lies beside it.
/// Blocks.
pub(crate) fn record(
    recorder: &dyn Recorder,
    wanted: &ScreenWanted,
    waits: &Waits,
) -> Result<(PathBuf, String), String> {
    let source = source(recorder, wanted.asked.source.as_deref())?;
    let mut inputs = vec![Input::Screen(source.id.clone())];
    if wanted.asked.with_mic {
        inputs.push(microphone(recorder)?);
    }
    let files = Files::new(&wanted.project, inputs)?;
    let plan = TakePlan {
        fps: wanted.fps,
        inputs: files.inputs.clone(),
        left_out: Vec::new(),
    };
    let taken = recorder
        .prepare(&plan, waits)
        .map_err(told)
        .and_then(|take| {
            files.note();
            follow(take, wanted.asked.seconds, &wanted.work)
        });
    if let Err(why) = taken {
        files.remove();
        return Err(why);
    }
    Ok((files.inputs[0].1.clone(), source.name))
}

fn follow(mut take: Box<dyn Take>, seconds: f64, work: &CancellationToken) -> Result<(), String> {
    take.begin();
    while take.seconds() < seconds && take.problem().is_none() {
        if work.is_cancelled() {
            return Err(STOPPED.to_owned());
        }
        thread::sleep(LOOKS_AGAIN_AFTER);
    }
    let recorded = take.finish().map_err(told)?;
    match recorded.parts.iter().any(|part| part.part == Part::Screen) {
        true => Ok(()),
        false => Err("The screen gave no picture.".to_owned()),
    }
}

fn told(problem: CaptureProblem) -> String {
    match problem {
        CaptureProblem::NotAllowed(Right::Screen) => NO_SCREEN.to_owned(),
        CaptureProblem::NotAllowed(Right::Microphone) => NO_MICROPHONE.to_owned(),
        problem => problem.to_string(),
    }
}

fn source(recorder: &dyn Recorder, name: Option<&str>) -> Result<Source, String> {
    if recorder.access(Right::Screen) == Access::NotAsked {
        recorder.ask(Right::Screen);
    }
    let sources = recorder.sources().map_err(told)?;
    if let Some(source) = named(&sources, name) {
        return Ok(source.clone());
    }
    let there = sources.iter().filter_map(|source| match source.kind {
        SourceKind::Screen => Some(source.name.as_str()),
        SourceKind::Window => source.app.as_deref(),
    });
    let there: IndexSet<_> = there.collect();
    let there: Vec<_> = there.into_iter().collect();
    Err(format!(
        "Name one of these screens or apps as source: {}.",
        there.join(", ")
    ))
}

/// macOS isn't asked here: it ends a program whose app doesn't say what it needs a microphone for.
fn microphone(recorder: &dyn Recorder) -> Result<Input, String> {
    if recorder.access(Right::Microphone) != Access::Allowed {
        return Err(NO_MICROPHONE.to_owned());
    }
    let first = recorder.microphones().into_iter().next();
    let first = first.ok_or("There is no microphone on this Mac.")?;
    Ok(Input::Microphone(first.id))
}

struct Files {
    project: PathBuf,
    folder: PathBuf,
    inputs: Vec<(Input, PathBuf)>,
}

impl Files {
    fn new(project: &Path, inputs: Vec<Input>) -> Result<Self, String> {
        let stamp = ZonedDateTime::now().strftime("%Y%m%d-%H%M%S");
        let folder = Path::new(CAPTURE_FOLDER).join(format!("Take {stamp}"));
        let folder = folder_in_project(project, folder)
            .map_err(|error| format!("The project's folder can't be written to: {error}."))?;
        let inputs = inputs.into_iter().map(|input| {
            let name = match input.part() {
                Part::Microphone => MICROPHONE_FILE,
                _ => "screen.mp4",
            };
            (input, folder.join(name))
        });
        Ok(Self {
            project: project.to_owned(),
            inputs: inputs.collect(),
            folder,
        })
    }

    /// Whoever opens the project after a crash is asked about what is there of it.
    fn note(&self) {
        let parts = self.inputs.iter().map(|(input, path)| MultiPart {
            path: path.to_string_lossy().into_owned(),
            kind: match input.part() {
                Part::Microphone => TakeKind::Voiceover,
                _ => TakeKind::Screen,
            },
            device: None,
            offset_ms: 0.0,
            recorded_ms: None,
        });
        let take = SaveMulti {
            parts: parts.collect(),
            name: None,
            place_at: None,
            layout: None,
        };
        if let Err(error) = note_take(&self.project, &take) {
            tracing::warn!("a take that begins couldn't be noted: {error}");
        }
    }

    fn remove(&self) {
        if let Err(error) = fs::remove_dir_all(&self.folder) {
            tracing::warn!("a take that wasn't kept is still there: {error}");
            return;
        }
        if let Ok(stored) = self.folder.strip_prefix(&self.project) {
            forget(&self.project, &stored.to_string_lossy());
        }
    }
}
