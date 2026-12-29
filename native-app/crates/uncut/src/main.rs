//! The app.

#[cfg(target_os = "macos")]
mod app;
#[cfg(all(target_os = "macos", feature = "driver"))]
mod hands;
#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
mod keeper;
#[cfg(target_os = "macos")]
mod mock;
#[cfg(target_os = "macos")]
mod models;
#[cfg(target_os = "macos")]
mod real;

use std::process::ExitCode;

/// Tests of the program record a Mac that is drawn.
#[cfg(all(target_os = "macos", feature = "driver"))]
fn with_drawn_devices(options: uncut_server::Options) -> uncut_server::Options {
    uncut_server::Options {
        recorder: real::drawn_devices().or(options.recorder),
        ..options
    }
}

#[cfg(not(all(target_os = "macos", feature = "driver")))]
fn with_drawn_devices(options: uncut_server::Options) -> uncut_server::Options {
    options
}

/// An export runs in a process of its own, and so does the bridge between an agent and Uncut's
/// tools. Both are this program again, and so is the check of a plugin in a terminal.
/// `uncut server` serves projects to other computers.
fn main() -> ExitCode {
    let helper = uncut_server::run_as_export_worker()
        .or_else(uncut_server::run_as_mcp_bridge)
        .or_else(uncut_server::run_as_plugin_check)
        .or_else(|| uncut_server::cli::run_in_app(with_drawn_devices));
    if let Some(code) = helper {
        return code;
    }
    #[cfg(target_os = "macos")]
    app::main();
    ExitCode::SUCCESS
}
