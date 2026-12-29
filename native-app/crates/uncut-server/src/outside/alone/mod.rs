//! `uncut mcp`: Uncut's tools for Claude Code or Codex without its window, over stdin and stdout.
//! It has a project only while the agent works on it. One that the app has open is worked on there.

mod app;
mod arguments;
mod owner;
mod stdio;
mod words;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use std::{env, process, thread};

use clap::Parser as _;
use uncut_media::capture::Recorder;

use super::calls::Calls;
use crate::cli::{Stops, data_folder_or_default, start_service};
use crate::{Cards, Options, Telemetry, server_log};
use arguments::Arguments;
use owner::Owner;
use stdio::Lines;

pub(crate) const ARGUMENT: &str = "mcp";
/// For a call that is almost done when the agent goes away.
const LAST_ANSWERS: Duration = Duration::from_millis(500);
/// Exports and downloads end their programs in this time.
const TIME_TO_STOP: Duration = Duration::from_secs(10);

/// The arguments after `mcp` are its own.
pub(crate) fn run(change: impl FnOnce(Options) -> Options) -> ExitCode {
    let mut arguments: Vec<OsString> = env::args_os().collect();
    arguments.remove(1);
    let arguments = Arguments::parse_from(arguments);
    match serve(arguments, change) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[uncut] {error}");
            ExitCode::FAILURE
        }
    }
}

fn serve(arguments: Arguments, change: impl FnOnce(Options) -> Options) -> Result<(), String> {
    let lines = Lines::take().map_err(|error| format!("can't use stdin and stdout: {error}"))?;
    let data_folder = data_folder_or_default(arguments.data_dir.clone())?;
    server_log::start_quietly(&data_folder);
    let telemetry = Telemetry::start(&data_folder, true);
    telemetry.watch_for_crashes();
    let allowed = arguments.allow.clone();
    let service = start_service(&data_folder, telemetry.clone(), |options| {
        change(Options {
            cards: Cards::Nowhere(allowed),
            recorder: recorder(),
            makes_small_copies: false,
            ..options
        })
    })?;
    let stops = Stops::listen(&service).and_then(|stops| stops.or_hang_up(&service));
    let stops = stops.map_err(|error| error.to_string())?;
    let project = arguments.project.as_deref().map(absolute).transpose()?;
    let owner = Owner::new(service.core(), project, arguments.allow);
    service
        .core()
        .runtime
        .spawn(Arc::clone(&owner).look_after());
    let calls = Calls::new(owner.answers());
    service.block_on(async {
        tokio::select! {
            () = lines.serve(calls, LAST_ANSWERS) => {}
            () = stops.come() => {}
        }
    });
    tracing::info!("the agent is gone");
    thread::spawn(|| {
        thread::sleep(TIME_TO_STOP);
        process::exit(0);
    });
    drop(service);
    telemetry.finish();
    Ok(())
}

#[cfg(target_os = "macos")]
fn recorder() -> Option<Arc<dyn Recorder>> {
    Some(uncut_mac::capture::recorder_without_app())
}

#[cfg(not(target_os = "macos"))]
fn recorder() -> Option<Arc<dyn Recorder>> {
    None
}

fn absolute(path: &std::path::Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))
}
