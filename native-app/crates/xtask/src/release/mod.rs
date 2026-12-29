//! The folder with the files of a release: filled, signed for updates and checked. Nothing is sent
//! anywhere.

mod appcast;
mod carry;
mod check;
mod package;
mod report;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use sha2::{Digest, Sha256, Sha512};

pub const RELEASES: &str = "https://github.com/blazejkustra/uncut/releases";
pub const APPCAST: &str = "stable-appcast.xml";
/// The disk image under a name that stays, for the website's button.
pub const STEADY_IMAGE: &str = "Uncut-arm64.dmg";
pub const CASK: &str = "uncut.rb";

#[derive(clap::Subcommand)]
pub enum Task {
    /// Add what the older Uncut looks for in the newest release: its own last version
    Carry(carry::Args),
    /// Sign the zip for updates and write the list that the app reads. Runs on the Mac with the key
    Appcast(appcast::Args),
    /// Say what is missing or wrong in the folder
    Check(check::Args),
}

pub fn run(task: &Task) -> anyhow::Result<()> {
    match task {
        Task::Carry(args) => carry::run(args),
        Task::Appcast(args) => appcast::run(args),
        Task::Check(args) => check::run(args),
    }
}

pub fn own_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

pub fn image_name(version: &str) -> String {
    format!("Uncut-{version}-arm64.dmg")
}

fn sha256(file: &Path) -> anyhow::Result<String> {
    let sum = Sha256::digest(read(file)?);
    Ok(sum.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn sha512(file: &Path) -> anyhow::Result<Vec<u8>> {
    Ok(Sha512::digest(read(file)?).to_vec())
}

fn read(file: &Path) -> anyhow::Result<Vec<u8>> {
    fs::read(file).with_context(|| file.display().to_string())
}

/// What a tool says on its two outputs, and whether it was content.
fn ask(command: &mut Command) -> anyhow::Result<(bool, String)> {
    let output = command.output()?;
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    Ok((output.status.success(), text))
}

fn told(command: &mut Command) -> anyhow::Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let (is_content, text) = ask(command)?;
    if !is_content {
        bail!("{name}: {}", text.trim());
    }
    Ok(text)
}

fn folder(path: &Path) -> anyhow::Result<PathBuf> {
    fs::canonicalize(path).with_context(|| path.display().to_string())
}
