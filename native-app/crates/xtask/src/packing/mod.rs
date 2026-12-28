//! Makes the app and its disk image. Nothing is sent anywhere.

mod bundle;
mod disk;
mod notary;
mod notices;
mod paths;
mod sparkle;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use uncut_core::release::Channel;

use self::notary::Notary;
use crate::cargo;

pub use self::disk::zip_name;
pub use self::sparkle::fetched as sparkle_tools;

const PROFILE: &str = "dist";
pub const OLDEST_MACOS: &str = "14.0";
const IDENTITY: &str = "UNCUT_SIGN_IDENTITY";
const UPDATE_KEY: &str = "UNCUT_UPDATE_PUBLIC_KEY";

#[derive(clap::Args)]
pub struct Args {
    /// Such as 0.0.4 for a release, 0.0.5-nightly.20261024.12 for a nightly. Anything else, and none, makes
    /// a local app with a name and data of its own
    #[arg(long)]
    version: Option<String>,
    /// Where the app, the disk image and the zip go [default: target/dist-out]
    #[arg(long)]
    out: Option<PathBuf>,
    /// The folder that `node native/tools/build.ts` made
    #[arg(long)]
    tools: Option<PathBuf>,
    /// Keeps the test driver in, for a rehearsal with the app's tests
    #[arg(long)]
    with_driver: bool,
    /// Only the app, without a disk image and a zip
    #[arg(long)]
    app_only: bool,
}

/// What is made, and out of what.
struct Plan {
    root: PathBuf,
    version: String,
    channel: Channel,
    out: PathBuf,
    tools: PathBuf,
    /// Its name in the keychain, or how that begins. Without one macOS takes each build for another app and
    /// asks for its permissions again.
    identity: Option<String>,
    /// Without one the app never looks for updates.
    update_key: Option<String>,
    /// Without one other Macs refuse to open the app.
    notary: Option<Notary>,
}

impl Plan {
    fn new(args: &Args) -> anyhow::Result<Self> {
        let root = cargo::workspace_root();
        let version = args
            .version
            .clone()
            .unwrap_or_else(|| concat!(env!("CARGO_PKG_VERSION"), "-local").to_string());
        let beside = root.parent().unwrap_or(&root).join("native/tools/out");
        let plan = Self {
            channel: Channel::of(&version),
            version,
            out: args
                .out
                .clone()
                .unwrap_or_else(|| root.join("target/dist-out")),
            tools: args.tools.clone().unwrap_or(beside),
            identity: given(IDENTITY),
            update_key: given(UPDATE_KEY),
            notary: Notary::of_environment(),
            root,
        };
        for tool in bundle::TOOLS {
            if !plan.tools.join("bin").join(tool).is_file() {
                bail!(
                    "{} has no {tool}: run `node native/tools/build.ts` first, or name the folder with --tools",
                    plan.tools.display()
                );
            }
        }
        if plan.identity.is_none() {
            println!("dist: without {IDENTITY} macOS asks for permissions again after each build");
        }
        if plan.channel != Channel::Local && plan.update_key.is_none() {
            println!("dist: without {UPDATE_KEY} this app never looks for updates");
        }
        if let Some(notary) = &plan.notary {
            notary.check()?;
        }
        Ok(plan)
    }

    fn packaging(&self, name: &str) -> PathBuf {
        self.root.join("packaging").join(name)
    }
}

fn sign_with(identity: &str) -> Command {
    // Apple's clock is asked only for what other people get: notarisation wants its time.
    let timestamp = match identity.starts_with("Developer ID") {
        true => "--timestamp",
        false => "--timestamp=none",
    };
    let mut command = Command::new("/usr/bin/codesign");
    command.args(["--force", timestamp, "--sign", identity]);
    command
}

fn given(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let plan = Plan::new(args)?;
    let program = build(&plan, args.with_driver)?;
    fs::create_dir_all(&plan.out)?;
    let app = bundle::assemble(&plan, &program)?;
    println!("dist: {}, {}", app.display(), megabytes(folder_size(&app)?));
    if args.app_only {
        return Ok(());
    }
    if let Some(notary) = &plan.notary {
        approve_app(&plan, notary, &app)?;
    }
    let files = [disk::zip(&plan, &app)?, disk::image(&plan, &app)?];
    if let Some(notary) = &plan.notary {
        let [_, image] = &files;
        notary.approve(image)?;
        notary::staple(image)?;
    }
    for file in files {
        let size = fs::metadata(&file)?.len();
        println!("dist: {}, {}", file.display(), megabytes(size));
    }
    Ok(())
}

/// Apple takes no folders. The zip for updates is made after this, with the ticket in it.
fn approve_app(plan: &Plan, notary: &Notary, app: &Path) -> anyhow::Result<()> {
    let sent = plan.out.join("for-apple.zip");
    disk::pack(app, &sent)?;
    notary.approve(&sent)?;
    fs::remove_file(&sent)?;
    notary::staple(app)
}

fn build(plan: &Plan, with_driver: bool) -> anyhow::Result<PathBuf> {
    let mut command = cargo::command(&[
        "build",
        "--locked",
        "--profile",
        PROFILE,
        "--package",
        "uncut",
        "--no-default-features",
    ]);
    if with_driver {
        command.args(["--features", "driver"]);
    }
    command.env("MACOSX_DEPLOYMENT_TARGET", OLDEST_MACOS);
    command.env("UNCUT_VERSION", &plan.version);
    paths::hide(plan, &mut command)?;
    run_tool(&mut command)?;
    let metadata = cargo::metadata(&cargo::workspace_manifest(), cargo::MAC_TARGET)?;
    let target = metadata.target_directory.into_std_path_buf();
    Ok(target.join(PROFILE).join("uncut"))
}

fn run_tool(command: &mut Command) -> anyhow::Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .with_context(|| format!("starting {name}"))?;
    if !status.success() {
        bail!("{name} ended with {status}");
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> anyhow::Result<()> {
    run_tool(Command::new("/usr/bin/ditto").arg(from).arg(to))
}

fn folder_size(folder: &Path) -> anyhow::Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let about = entry.metadata()?;
        bytes += match about.is_dir() {
            true => folder_size(&entry.path())?,
            false => about.len(),
        };
    }
    Ok(bytes)
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}
