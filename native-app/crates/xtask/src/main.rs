mod cargo;
mod check_deps;
mod children;
mod gate;
mod licences;
mod lock;
mod packing;
mod release;
mod size;
mod sources;
mod tests;
mod tone;
mod writes;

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
    /// Fail if the app starts a program with more of its environment than the program needs
    CheckChildren,
    /// Fail if the app writes files without the check that keeps them in the project
    CheckWrites,
    /// Fail if a dependency has a licence outside the permitted list
    Licences(ManifestArgs),
    /// Print the size of the target folder and clean it above 12 GB
    Size,
    /// Make the tables that turn HDR colours into SDR ones, with the ffmpeg on the PATH
    Tone,
    /// Run the tests of all crates, several test files side by side
    Test,
    /// Make the app, its disk image and the zip for updates out of a release build
    Dist(packing::Args),
    /// Prepare the files of a release, sign them for updates and check them
    #[command(subcommand)]
    Release(release::Task),
    /// Run fmt, clippy, tests, judges, check-children, check-writes, check-deps and licences under the machine lock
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
        Task::CheckChildren => children::run(&cargo::workspace_root()),
        Task::CheckWrites => writes::run(&cargo::workspace_root()),
        Task::Licences(args) => licences::run(&args.path()),
        Task::Size => size::run(),
        Task::Tone => tone::run(),
        Task::Test => tests::run(),
        Task::Dist(args) => packing::run(&args),
        Task::Release(task) => release::run(&task),
        Task::Gate => gate::run(),
    }
}
