use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Context;
use cargo_metadata::{Metadata, MetadataCommand};

pub const MAC_TARGET: &str = "aarch64-apple-darwin";
pub const LINUX_TARGETS: [&str; 2] = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];

/// Found at run time: checkouts share a target folder, so the binary may come from another one.
/// `cargo run` says where this one's crate is.
pub fn workspace_root() -> PathBuf {
    let crate_folder = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let start = crate_folder.or_else(|| std::env::current_dir().ok());
    let start = start.unwrap_or_default();
    let mut folders = start.ancestors();
    let root = folders.find(|folder| folder.join("crates/xtask/Cargo.toml").is_file());
    root.expect("run xtask inside the workspace").to_path_buf()
}

pub fn workspace_manifest() -> PathBuf {
    workspace_root().join("Cargo.toml")
}

pub fn command(args: &[&str]) -> Command {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.current_dir(workspace_root()).args(args);
    command
}

pub fn metadata(manifest: &Path, target: &str) -> anyhow::Result<Metadata> {
    MetadataCommand::new()
        .manifest_path(manifest)
        .other_options(["--locked", "--filter-platform", target].map(String::from))
        .exec()
        .with_context(|| format!("reading the dependencies for {target}"))
}
