//! The process that makes one video. It ends with the program that started it, and takes everything
//! it has begun with it.

use std::io::{self, BufRead, Write};
use std::path::Path;
use std::process::{self, ExitCode};
use std::thread;
use std::time::{Duration, Instant};
use std::{env, sync::Arc};

use uncut_engine::{
    EngineError, ExportProgress, ExportStep as Step, export, measure_size, why_not_writable,
};
use uncut_media::tools::{Tools, stop_all_tools};
use uncut_media::{Cancel, MediaError};
use uncut_model::{Id, Project};
use uncut_protocol::{ExportStep, ExportStepKind};
use uncut_store::write_atomic;

use super::order::{Stage, Told, WorkOrder, name_of};
use super::system;
#[cfg(target_os = "macos")]
use crate::copies::{run_as_copy_worker, run_as_vision_worker};
use crate::library::ProjectFiles;
#[cfg(target_os = "macos")]
use crate::voices::run_as_voice_worker;

pub(super) const ARGUMENT: &str = "export-worker";
/// Less than others get, and still every core that is free.
const NICENESS: i32 = 10;
/// An encoder that writes the end of its file doesn't hear of a cancel, so it is killed then.
const TIME_FOR_TOOLS: Duration = Duration::from_millis(500);
/// A stop that takes longer means that something hangs.
const TIME_TO_STOP: Duration = Duration::from_secs(10);
const TELL_EVERY: Duration = Duration::from_millis(100);

/// Does the work when this process was started for it, and gives its exit code. Every program that
/// runs a service calls this first.
pub fn run_as_export_worker() -> Option<ExitCode> {
    let is_asked = env::args_os().nth(1).is_some_and(|first| first == ARGUMENT);
    is_asked
        .then(run)
        .or_else(run_as_copy_worker)
        .or_else(run_as_vision_worker)
        .or_else(run_as_voice_worker)
}

#[cfg(not(target_os = "macos"))]
fn run_as_copy_worker() -> Option<ExitCode> {
    None
}

#[cfg(not(target_os = "macos"))]
fn run_as_vision_worker() -> Option<ExitCode> {
    None
}

#[cfg(not(target_os = "macos"))]
fn run_as_voice_worker() -> Option<ExitCode> {
    None
}

fn run() -> ExitCode {
    let _ = rustix::process::nice(NICENESS);
    let mut order = String::new();
    let read = io::stdin().lock().read_line(&mut order);
    let order: Option<WorkOrder> = read.ok().and_then(|_| serde_json::from_str(&order).ok());
    let Some(order) = order else {
        eprintln!("[uncut] {ARGUMENT} is for Uncut itself: it exports what another Uncut asks for");
        return ExitCode::FAILURE;
    };
    let cancel = Cancel::default();
    stop_at_end_of_input(cancel.clone());
    let told = thread::scope(|scope| {
        // The Mac's writers don't like to be waited for on the first thread.
        let working = scope.spawn(|| work(order, &cancel));
        working.join().unwrap_or_else(|_| Told::Failed {
            message: "The export stopped after an error of its own.".into(),
            at: Stage::Unknown,
        })
    });
    let is_done = matches!(told, Told::Done { .. } | Told::Measured { .. });
    tell(&told);
    if is_done {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn stop_at_end_of_input(cancel: Cancel) {
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        cancel.cancel();
        thread::sleep(TIME_FOR_TOOLS);
        stop_all_tools();
        thread::sleep(TIME_TO_STOP);
        process::exit(1);
    });
}

fn work(mut order: WorkOrder, cancel: &Cancel) -> Told {
    let is_measured = order.is_measured;
    #[cfg(target_os = "macos")]
    let _awake = (!is_measured).then(|| uncut_mac::KeepAwake::new("Exporting a video"));
    let subtitles_file = order.subtitles_file.take();
    let (folder, settings) = match order.settings() {
        Ok(settings) => settings,
        Err(message) => {
            return Told::Failed {
                message,
                at: Stage::Measure,
            };
        }
    };
    let files = ProjectFiles::new(&folder, &settings.project);
    let files = Arc::new(files.measuring(Tools::from_environment(), cancel.clone()));
    let mut progress = Progress::default();
    let failed = |error: EngineError| match error {
        EngineError::Cancelled => Told::Cancelled,
        _ if cancel.is_cancelled() => Told::Cancelled,
        error => Told::Failed {
            message: sentence(&error, &settings.project, &files),
            at: stage_of(&error),
        },
    };
    let library = Arc::clone(&files) as _;
    if is_measured {
        let measured = system::platform()
            .and_then(|platform| measure_size(&platform, library, &settings, cancel));
        return measured.map_or_else(failed, |bytes| Told::Measured { bytes });
    }
    let made = system::platform().and_then(|platform| {
        export(
            &platform,
            library,
            &settings,
            &mut |now| progress.tell(now),
            cancel,
        )
    });
    let made = made.and_then(|report| {
        if let Some((path, text)) = subtitles_file {
            write_beside(&path, &text, settings.overwrite)?;
        }
        Ok(report)
    });
    match made {
        Ok(report) => Told::Done {
            encoder: name_of(report.encoder),
            warnings: report.warnings,
        },
        Err(error) => failed(error),
    }
}

/// The video is in place already, and stays.
fn write_beside(path: &Path, text: &str, overwrite: bool) -> Result<(), EngineError> {
    if !overwrite && path.symlink_metadata().is_ok() {
        let name = crate::paths::name_of(path);
        return Err(EngineError::Refused(format!(
            "{name} appeared in that folder while exporting; the subtitles weren't saved there. \
             The video was."
        )));
    }
    let folder = path.parent().unwrap_or(path);
    write_atomic(path, text).map_err(|error| EngineError::Refused(why_not_writable(&error, folder)))
}

/// The first and the last, and in between no more than somebody wants to read.
#[derive(Default)]
struct Progress {
    last: Option<Instant>,
}

impl Progress {
    fn tell(&mut self, now: ExportProgress) {
        let is_count = now.total > 0;
        let is_news = !is_count
            || now.done == 0
            || now.done == now.total
            || self.last.is_none_or(|last| last.elapsed() >= TELL_EVERY);
        if !is_news {
            return;
        }
        self.last = Some(Instant::now());
        let count = |number: u64| is_count.then_some(number as f64);
        let step = |kind| Told::Preparing {
            step: ExportStep {
                kind,
                done: count(now.done),
                total: count(now.total),
            },
        };
        tell(&match now.step {
            Step::Sound => step(ExportStepKind::Sound),
            Step::Graphics => step(ExportStepKind::Graphics),
            Step::Shaders => step(ExportStepKind::Shaders),
            Step::Loudness => step(ExportStepKind::Loudness),
            Step::Reverse => step(ExportStepKind::Reverse),
            Step::Vision => step(ExportStepKind::Vision),
            Step::Rendering => Told::Rendering {
                progress: now.done as f64 / now.total.max(1) as f64,
                eta: now.eta,
            },
        });
    }
}

/// Nobody may be left to hear it.
fn tell(told: &Told) {
    if let Ok(line) = serde_json::to_string(told) {
        let _ = writeln!(io::stdout(), "{line}");
    }
}

fn stage_of(error: &EngineError) -> Stage {
    match error {
        EngineError::Media {
            error: MediaError::MissingTool(_),
            ..
        } => Stage::NoFfmpeg,
        EngineError::Media { media: Some(_), .. } => Stage::MissingMedia,
        EngineError::Media { media: None, .. } | EngineError::Cancelled => Stage::Encode,
        EngineError::Render(_) => Stage::Shader,
        EngineError::Audio(_) => Stage::Loudness,
        EngineError::Graphic { .. } => Stage::Rasterise,
        EngineError::Exists(_) => Stage::Move,
        EngineError::Refused(_) => Stage::Measure,
    }
}

fn sentence(error: &EngineError, project: &Project, files: &ProjectFiles) -> String {
    match error {
        EngineError::Media {
            media: Some(media),
            error,
        } => trouble_with(media, error, project, files),
        EngineError::Media {
            error: MediaError::DiskFull,
            ..
        } => "The disk is full. Free some space or choose another disk, then export again.".into(),
        EngineError::Media { media: None, error } => {
            format!("The video couldn't be encoded: {error}.")
        }
        EngineError::Render(error) => format!("The pictures couldn't be drawn: {error}."),
        EngineError::Audio(error) => format!("The sound couldn't be mixed: {error}."),
        EngineError::Graphic { message, .. } => message.clone(),
        EngineError::Exists(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            format!(
                "{name} appeared in that folder while exporting; the export wasn't moved there."
            )
        }
        EngineError::Refused(sentence) => sentence.clone(),
        EngineError::Cancelled => "The export was cancelled.".into(),
    }
}

fn trouble_with(media: &Id, error: &MediaError, project: &Project, files: &ProjectFiles) -> String {
    let known = project.media.iter().find(|known| known.id == *media);
    let name = known.map_or(media.as_str(), |known| known.name.as_str());
    let path = files.path(media);
    match (error, path) {
        (MediaError::NotFound(_), Some(path)) => {
            super::checks::missing(&[format!("{name} ({})", path.display())])
        }
        _ => format!("{name} couldn't be read: {error}."),
    }
}
