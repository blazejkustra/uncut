//! The app inside a file that people download.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use tempfile::TempDir;

use super::told;

const APP: &str = "Uncut.app";

/// The app, unpacked or on a disk image, for as long as this lives.
pub struct Package {
    folder: TempDir,
    is_mounted: bool,
}

impl Package {
    pub fn unzipped(zip: &Path) -> anyhow::Result<Self> {
        let folder = tempfile::tempdir()?;
        told(
            Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(zip)
                .arg(folder.path()),
        )?;
        Self::with_app(folder, false)
    }

    pub fn mounted(image: &Path) -> anyhow::Result<Self> {
        let folder = tempfile::tempdir()?;
        told(
            Command::new("/usr/bin/hdiutil")
                .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
                .arg(folder.path())
                .arg(image),
        )?;
        Self::with_app(folder, true)
    }

    fn with_app(folder: TempDir, is_mounted: bool) -> anyhow::Result<Self> {
        let package = Self { folder, is_mounted };
        if !package.app().is_dir() {
            bail!("there is no {APP} in it");
        }
        Ok(package)
    }

    pub fn app(&self) -> PathBuf {
        self.folder.path().join(APP)
    }

    /// A text of the app's Info.plist.
    pub fn fact(&self, name: &str) -> anyhow::Result<String> {
        let text = told(
            Command::new("/usr/bin/plutil")
                .args(["-extract", name, "raw", "-o", "-"])
                .arg(self.app().join("Contents/Info.plist")),
        );
        let text = text.with_context(|| format!("the app doesn't say its {name}"))?;
        Ok(text.trim().to_owned())
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        if self.is_mounted {
            let mut detach = Command::new("/usr/bin/hdiutil");
            let _ = told(detach.args(["detach", "-force"]).arg(self.folder.path()));
        }
    }
}
