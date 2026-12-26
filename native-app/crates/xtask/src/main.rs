mod cargo;
mod check_deps;
mod gate;
mod licences;
mod lock;
mod size;
mod tone;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "Build and release tasks for the native app")]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Fail if a crate of the Linux server reaches a macOS-only crate
    CheckDeps(ManifestArgs),
    /// Fail if a dependency has a licence outside the permitted list
    Licences(ManifestArgs),
    /// Print the size of the target folder and clean it above 12 GB
    Size,
    /// Make the tables that turn HDR colours into SDR ones, with the ffmpeg on the PATH
    Tone,
    /// Run fmt, clippy, tests, check-deps and licences under the machine lock
    Gate,
}

#[derive(clap::Args)]
struct ManifestArgs {
    /// Check another workspace instead of this one
    #[arg(long, value_name = "CARGO_TOML")]
    manifest_path: Option<PathBuf>,
}

impl ManifestArgs {
    fn path(self) -> PathBuf {
        self.manifest_path.unwrap_or_else(cargo::workspace_manifest)
    }
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().task {
        Task::CheckDeps(args) => check_deps::run(&args.path()),
        Task::Licences(args) => licences::run(&args.path()),
        Task::Size => size::run(),
        Task::Tone => tone::run(),
        Task::Gate => gate::run(),
    }
}
