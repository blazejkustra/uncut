//! Apple's approval of what other people get, and the ticket that says so without the internet.

use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

use anyhow::bail;

use super::{given, run_tool};

const PROFILE: &str = "UNCUT_NOTARY_PROFILE";
const KEYCHAIN: &str = "UNCUT_NOTARY_KEYCHAIN";
/// Right after the approval Apple may not have the ticket yet.
const TICKET_TRIES: usize = 5;
const TICKET_WAITS: Duration = Duration::from_secs(15);

/// A profile that `notarytool store-credentials` made.
pub struct Notary {
    profile: String,
    keychain: Option<String>,
}

impl Notary {
    pub fn of_environment() -> Option<Self> {
        Some(Self {
            profile: given(PROFILE)?,
            keychain: given(KEYCHAIN),
        })
    }

    /// Fails before the long build when Apple wouldn't take the profile.
    pub fn check(&self) -> anyhow::Result<()> {
        let answer = self.tool("history").output()?;
        if !answer.status.success() {
            let why = String::from_utf8_lossy(&answer.stderr);
            bail!("notarytool can't use the profile: {}", why.trim());
        }
        Ok(())
    }

    pub fn approve(&self, file: &Path) -> anyhow::Result<()> {
        println!("dist: Apple looks at {}", file.display());
        let answer = self
            .tool("submit")
            .args(["--wait", "--output-format", "json"])
            .arg(file)
            .output()?;
        let text = String::from_utf8_lossy(&answer.stdout);
        let answer: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if answer["status"] == "Accepted" {
            return Ok(());
        }
        if let Some(id) = answer["id"].as_str() {
            self.tool("log").arg(id).status()?;
        }
        bail!("Apple didn't approve {}: {text}", file.display())
    }

    fn tool(&self, order: &str) -> Command {
        let mut command = Command::new("/usr/bin/xcrun");
        command.args(["notarytool", order, "--keychain-profile", &self.profile]);
        if let Some(keychain) = &self.keychain {
            command.args(["--keychain", keychain]);
        }
        command
    }
}

pub fn staple(file: &Path) -> anyhow::Result<()> {
    let mut stapler = Command::new("/usr/bin/xcrun");
    stapler.args(["stapler", "staple", "-q"]).arg(file);
    for _ in 1..TICKET_TRIES {
        if stapler.status()?.success() {
            return Ok(());
        }
        thread::sleep(TICKET_WAITS);
    }
    run_tool(&mut stapler)
}
