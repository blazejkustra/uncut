//! What people download: a disk image with a window to install from, and the zip of updates.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use uncut_core::release::Channel;

use super::{Plan, copy, run_tool};

pub fn zip(plan: &Plan, app: &Path) -> anyhow::Result<PathBuf> {
    let file = plan.out.join(zip_name(&plan.version));
    remove(&file)?;
    run_tool(
        Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(app)
            .arg(&file),
    )?;
    if plan.channel == Channel::Stable {
        cask(plan, &file)?;
    }
    Ok(file)
}

pub fn zip_name(version: &str) -> String {
    format!("Uncut-{version}-arm64-mac.zip")
}

/// The file of the Homebrew tap for this very zip.
fn cask(plan: &Plan, zip: &Path) -> anyhow::Result<()> {
    let output = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .arg(zip)
        .output()?;
    let sum = String::from_utf8(output.stdout)?;
    let sum = sum.split_whitespace().next().unwrap_or_default();
    let cask = fs::read_to_string(plan.packaging("uncut.rb"))?
        .replace("{{version}}", &plan.version)
        .replace("{{sha256}}", sum)
        .replace("{{zip}}", &zip_name("#{version}"));
    fs::write(plan.out.join("uncut.rb"), cask)?;
    Ok(())
}

pub fn image(plan: &Plan, app: &Path) -> anyhow::Result<PathBuf> {
    let product = plan.channel.product();
    let file = plan.out.join(format!("Uncut-{}-arm64.dmg", plan.version));
    remove(&file)?;
    let inside = plan.out.join("image");
    if inside.exists() {
        fs::remove_dir_all(&inside)?;
    }
    fs::create_dir_all(&inside)?;
    copy(app, &inside.join(format!("{product}.app")))?;
    symlink("/Applications", inside.join("Applications"))?;
    fs::copy(
        plan.packaging("dmg/background.tiff"),
        inside.join(".background.tiff"),
    )?;
    let window = format!("dmg/{product}.DS_Store");
    fs::copy(plan.packaging(&window), inside.join(".DS_Store"))?;
    run_tool(
        Command::new("/usr/bin/hdiutil")
            .args(["create", "-quiet", "-fs", "HFS+", "-format", "ULMO"])
            .args(["-volname", product, "-srcfolder"])
            .arg(&inside)
            .arg(&file),
    )?;
    fs::remove_dir_all(&inside)?;
    if let Some(identity) = &plan.identity {
        run_tool(
            Command::new("/usr/bin/codesign")
                .args(["--timestamp", "--sign", identity])
                .arg(&file),
        )?;
    }
    Ok(file)
}

fn remove(file: &Path) -> anyhow::Result<()> {
    if file.exists() {
        fs::remove_file(file)?;
    }
    Ok(())
}
