//! The part that installs updates: Sparkle as its makers built it, without what this app has no use for.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::bail;
use uncut_core::release::Channel;

use super::{Plan, copy, given, run_tool};

const VERSION: &str = "2.11.1";
const SHA256: &str = "d1ab0b72bb04127d1bc3c530a65521a69399149c772d18937e4b5a18a73ade98";
const RELEASES: &str = "https://github.com/blazejkustra/uncut/releases";
/// Another list of releases, for a rehearsal on this Mac.
const FEED: &str = "UNCUT_UPDATE_FEED_URL";
/// Its helpers for sandboxed apps, and what only compilers read.
const UNUSED: [&str; 4] = ["XPCServices", "Headers", "PrivateHeaders", "Modules"];
const INSIDE: &str = "Sparkle.framework/Versions/B";

pub fn add(plan: &Plan, frameworks: &Path) -> anyhow::Result<()> {
    let framework = frameworks.join("Sparkle.framework");
    copy(&fetched(&plan.root)?.join("Sparkle.framework"), &framework)?;
    for name in UNUSED {
        fs::remove_file(framework.join(name))?;
        fs::remove_dir_all(framework.join("Versions/B").join(name))?;
    }
    keep_english(&framework.join("Versions/B/Resources"))
}

fn keep_english(resources: &Path) -> anyhow::Result<()> {
    for entry in fs::read_dir(resources)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_english = name.starts_with("en") || name.starts_with("Base");
        if name.ends_with(".lproj") && !is_english {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// What is signed on its own, the innermost first.
pub fn parts(frameworks: &Path) -> Vec<PathBuf> {
    let inside = frameworks.join(INSIDE);
    let framework = frameworks.join("Sparkle.framework");
    let parts = [
        inside.join("Autoupdate"),
        inside.join("Updater.app"),
        framework,
    ];
    parts.into_iter().filter(|part| part.exists()).collect()
}

/// Where the app looks for its updates, and the key that they are signed with.
pub fn settings(plan: &Plan) -> String {
    let feed = given(FEED).or_else(|| feed_of(plan.channel));
    let (Some(key), Some(feed)) = (&plan.update_key, feed) else {
        return String::new();
    };
    let texts = [("SUFeedURL", feed.as_str()), ("SUPublicEDKey", key)];
    let texts = texts.map(|(name, value)| format!("<key>{name}</key>\n  <string>{value}</string>"));
    // The app asks by itself, when nothing runs.
    let answers = [
        ("SUEnableAutomaticChecks", false),
        ("SUEnableSystemProfiling", false),
    ];
    let answers = answers.map(|(name, value)| format!("<key>{name}</key>\n  <{value}/>"));
    [texts, answers].concat().join("\n  ")
}

fn feed_of(channel: Channel) -> Option<String> {
    let place = match channel {
        Channel::Stable => "latest/download",
        Channel::Nightly => "download/nightly",
        Channel::Local => return None,
    };
    Some(format!("{RELEASES}/{place}/{}", channel.feed()?))
}

/// Sparkle's release, unpacked under target.
pub fn fetched(root: &Path) -> anyhow::Result<PathBuf> {
    let folder = root.join("target/sparkle").join(VERSION);
    if folder.join("Sparkle.framework").is_dir() {
        return Ok(folder);
    }
    fs::create_dir_all(&folder)?;
    let archive = folder.join("archive.tar.xz");
    let address = format!(
        "https://github.com/sparkle-project/Sparkle/releases/download/{VERSION}/Sparkle-{VERSION}.tar.xz"
    );
    run_tool(
        Command::new("/usr/bin/curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--output",
            ])
            .arg(&archive)
            .arg(address),
    )?;
    let sum = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .arg(&archive)
        .output()?;
    if !String::from_utf8_lossy(&sum.stdout).starts_with(SHA256) {
        bail!("Sparkle {VERSION} isn't the file that was checked");
    }
    run_tool(
        Command::new("/usr/bin/tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&folder)
            .args(["Sparkle.framework", "bin", "LICENSE"]),
    )?;
    Ok(folder)
}
