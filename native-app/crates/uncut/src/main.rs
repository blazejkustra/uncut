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

use std::process::ExitCode;

/// An export runs in a process of its own, which is this program again.
fn main() -> ExitCode {
    if let Some(code) = uncut_server::run_as_export_worker() {
        return code;
    }
    #[cfg(target_os = "macos")]
    app::main();
    ExitCode::SUCCESS
}
