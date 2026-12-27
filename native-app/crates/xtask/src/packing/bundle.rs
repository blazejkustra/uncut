//! The folder that is the app: the program, its tools, its texts and its signature.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Context;
use uncut_core::release::Channel;

use super::{Plan, copy, notices, run_tool, sparkle};

pub const TOOLS: [&str; 3] = ["ffmpeg", "ffprobe", "whisper-cli"];

pub fn assemble(plan: &Plan, program: &Path) -> anyhow::Result<PathBuf> {
    let app = plan.out.join(format!("{}.app", plan.channel.product()));
    if app.exists() {
        fs::remove_dir_all(&app)?;
    }
    let contents = app.join("Contents");
    let resources = contents.join("Resources");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(&resources)?;
    fs::copy(program, contents.join("MacOS/uncut"))?;
    fs::write(contents.join("Info.plist"), information(plan)?)?;
    fs::write(contents.join("PkgInfo"), "APPL????")?;

    let icon = match plan.channel {
        Channel::Nightly => "icon-nightly.icns",
        Channel::Stable | Channel::Local => "icon.icns",
    };
    fs::copy(plan.packaging(icon), resources.join("icon.icns"))?;
    fs::copy(
        plan.packaging("project.icns"),
        resources.join("project.icns"),
    )?;
    for part in ["bin", "lib", "licenses"] {
        copy(&plan.tools.join(part), &resources.join("tools").join(part))?;
    }
    fs::copy(licence(plan), resources.join("LICENSE.txt"))?;
    let notices = notices::write(plan).context("the third-party notices")?;
    fs::write(resources.join("THIRD_PARTY_NOTICES.txt"), notices)?;
    if plan.update_key.is_some() {
        sparkle::add(plan, &contents.join("Frameworks"))?;
    }
    sign(plan, &app)?;
    Ok(app)
}

fn licence(plan: &Plan) -> PathBuf {
    plan.root.parent().unwrap_or(&plan.root).join("LICENSE")
}

fn information(plan: &Plan) -> anyhow::Result<String> {
    let template = fs::read_to_string(plan.packaging("Info.plist"))?;
    let rank = match plan.channel {
        Channel::Stable => "Owner",
        Channel::Nightly | Channel::Local => "Alternate",
    };
    let facts = [
        ("{{name}}", plan.channel.product().to_string()),
        ("{{id}}", plan.channel.bundle_id().to_string()),
        ("{{version}}", plan.version.clone()),
        ("{{build}}", build_number(&plan.version)),
        ("{{rank}}", rank.to_string()),
        ("{{updates}}", sparkle::settings(plan)),
    ];
    Ok(facts
        .iter()
        .fold(template, |text, (name, value)| text.replace(name, value)))
}

/// Its numbers in order, which is what macOS and Sparkle compare.
fn build_number(version: &str) -> String {
    let parts = version.split(['.', '-']);
    let numbers: Vec<&str> = parts
        .filter(|part| part.bytes().all(|it| it.is_ascii_digit()))
        .collect();
    numbers.join(".")
}

/// From the inside out: a signature covers what lies inside.
fn sign(plan: &Plan, app: &Path) -> anyhow::Result<()> {
    let contents = app.join("Contents");
    let tools = contents.join("Resources/tools");
    for folder in [tools.join("lib"), tools.join("bin")] {
        for file in fs::read_dir(folder)? {
            sign_one(plan, &file?.path(), &[])?;
        }
    }
    let frameworks = contents.join("Frameworks");
    for part in sparkle::parts(&frameworks) {
        sign_one(plan, &part, &[])?;
    }
    if plan.identity.is_some() {
        let entitlements = plan.packaging("entitlements.plist");
        let entitlements = entitlements.to_string_lossy();
        return sign_one(plan, app, &["--entitlements", &entitlements]);
    }
    // Privacy grants stay with the name; the usual identity of such a signature changes with each build.
    let name = format!("=designated => identifier \"{}\"", plan.channel.bundle_id());
    sign_one(plan, app, &["--requirements", &name])
}

fn sign_one(plan: &Plan, path: &Path, more: &[&str]) -> anyhow::Result<()> {
    let mut command = Command::new("/usr/bin/codesign");
    command.arg("--force");
    match &plan.identity {
        Some(identity) => command.args(["--options", "runtime", "--timestamp", "--sign", identity]),
        None => command.args(["--sign", "-"]),
    };
    command.args(more).arg(path);
    run_tool(&mut command)?;
    run_tool(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(path),
    )
}

#[cfg(test)]
mod tests {
    use super::build_number;

    #[test]
    fn later_versions_have_higher_numbers() {
        assert_eq!(build_number("0.0.4"), "0.0.4");
        assert_eq!(
            build_number("0.0.5-nightly.20261024.12"),
            "0.0.5.20261024.12"
        );
        assert_eq!(build_number("0.0.1-local"), "0.0.1");
    }
}
