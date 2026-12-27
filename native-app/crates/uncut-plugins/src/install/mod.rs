//! Installs a plugin from a folder or a git repository. Everything is checked and copied beside
//! its place first, and then swapped in. Installing never allows a plugin.

pub(crate) mod files;
mod git;
mod source;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::json;
use uncut_compat::trouble;
use uncut_protocol::PluginSource;
use uuid::Uuid;

pub use files::{Entry, EntryKind, Limits, MOST_BYTES, MOST_FILES, check as check_files};
pub use git::{Git, MOST_CLONE_BYTES};
pub use source::{Source, check_branch};

use crate::folder::Folder;
use crate::manifest::{MANIFEST_FILE, Manifest, check_manifest};
use crate::shipped;

static LITTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\.(install|old|remove)-[0-9a-f]+$").expect("the pattern is a constant")
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallReason {
    Invalid,
    /// It has the id of a plugin that is part of Uncut. Possible when asked for on purpose.
    ReplacesBundled,
    Io,
}

/// A refusal in one sentence.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct InstallError {
    pub reason: InstallReason,
    pub message: String,
}

impl InstallError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            reason: InstallReason::Invalid,
            message: message.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self {
            reason: InstallReason::Io,
            message: message.into(),
        }
    }
}

impl From<io::Error> for InstallError {
    fn from(error: io::Error) -> Self {
        Self::io(format!("Couldn't install it: {}.", trouble::reason(&error)))
    }
}

/// Where plugins are installed, and what they may not take.
#[derive(Clone, Debug)]
pub struct Installer {
    /// Each plugin gets a folder named by its id in here.
    pub root: PathBuf,
    pub built_in: HashSet<String>,
    /// The names of the plugins that are part of Uncut, by id.
    pub bundled: HashMap<String, String>,
    /// None when git isn't installed.
    pub git: Option<Git>,
}

#[derive(Clone, Debug, Default)]
pub struct Wanted {
    pub source: String,
    pub branch: Option<String>,
    pub may_replace_bundled: bool,
}

/// A checked copy beside its place. Dropping it takes the copy away.
#[derive(Debug)]
pub struct Prepared {
    pub id: String,
    pub name: String,
    pub source: Source,
    pub branch: Option<String>,
    pub commit: Option<String>,
    root: PathBuf,
    staging: Litter,
}

/// A folder that is deleted at the end.
#[derive(Debug)]
struct Litter(PathBuf);

impl Drop for Litter {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("couldn't delete {}: {error}", self.0.display());
        }
    }
}

impl Installer {
    pub async fn prepare(&self, wanted: &Wanted) -> Result<Prepared, InstallError> {
        let source = Source::read(&wanted.source)?;
        let branch = check_branch(wanted.branch.as_deref())?;
        match &source {
            Source::Folder(_) if branch.is_some() => Err(InstallError::invalid(
                "A branch or tag only goes with a git URL.",
            )),
            Source::Folder(folder) => {
                let from = self.folder(folder)?;
                let top = "that folder";
                self.stage(&from, top, wanted, source.clone(), None, None)
            }
            Source::Git(address) => {
                let git = self.git.as_ref().ok_or_else(|| {
                    InstallError::invalid(
                        "Installing from a git URL needs git, which isn't installed \
                         (xcode-select --install installs it).",
                    )
                })?;
                let temporary = Litter(std::env::temp_dir().join(name("uncut-plugin")));
                let clone = temporary.0.join("clone");
                fs::create_dir_all(&temporary.0)?;
                let commit = git.clone(address, branch.as_deref(), &clone).await?;
                let top = "that repository";
                self.stage(&clone, top, wanted, source.clone(), branch, Some(commit))
            }
        }
    }

    /// Unpacks a plugin that comes with Uncut.
    pub fn prepare_shipped(&self, folder: &Folder) -> Result<Prepared, InstallError> {
        let Folder::Shipped(path) = folder else {
            return Err(InstallError::invalid(
                "That plugin doesn't come with Uncut.",
            ));
        };
        let temporary = Litter(std::env::temp_dir().join(name("uncut-plugin")));
        fs::create_dir_all(&temporary.0)?;
        shipped::unpack(path, &temporary.0)?;
        let source = Source::Folder(PathBuf::from(folder.shown()));
        let wanted = Wanted::default();
        self.stage(&temporary.0, "that folder", &wanted, source, None, None)
    }

    fn folder(&self, folder: &Path) -> Result<PathBuf, InstallError> {
        let from = folder.canonicalize().ok().filter(|from| from.is_dir());
        let from = from.ok_or_else(|| {
            InstallError::invalid(format!("There's no folder at {}.", folder.display()))
        })?;
        fs::create_dir_all(&self.root)?;
        if from.starts_with(self.root.canonicalize()?) {
            return Err(InstallError::invalid(
                "That folder is already in Uncut's plugins folder.",
            ));
        }
        Ok(from)
    }

    fn stage(
        &self,
        from: &Path,
        top: &str,
        wanted: &Wanted,
        source: Source,
        branch: Option<String>,
        commit: Option<String>,
    ) -> Result<Prepared, InstallError> {
        let manifest = self.manifest(from, top)?;
        if let Some(bundled) = self.bundled.get(&manifest.id)
            && !wanted.may_replace_bundled
        {
            return Err(InstallError {
                reason: InstallReason::ReplacesBundled,
                message: format!(
                    "{} has the id {}, like {bundled}, which ships with Uncut. Installing it \
                     replaces that one until you remove it.",
                    manifest.name, manifest.id
                ),
            });
        }
        let entries = files::check(from, Limits::default())?;
        fs::create_dir_all(&self.root)?;
        let staging = Litter(self.root.join(name(".install")));
        files::copy(&from.canonicalize()?, &staging.0, &entries)
            .map_err(|error| cannot_copy(&self.root, &error))?;
        Ok(Prepared {
            id: manifest.id,
            name: manifest.name,
            source,
            branch,
            commit,
            root: self.root.clone(),
            staging,
        })
    }

    fn manifest(&self, folder: &Path, top: &str) -> Result<Manifest, InstallError> {
        let text = fs::read(folder.join(MANIFEST_FILE)).map_err(|error| {
            InstallError::invalid(if error.kind() == io::ErrorKind::NotFound {
                format!(
                    "There's no {MANIFEST_FILE} at the top of {top}, so it isn't an Uncut plugin."
                )
            } else {
                format!(
                    "Its {MANIFEST_FILE} can't be read: {}.",
                    trouble::reason(&error)
                )
            })
        })?;
        let raw = str::from_utf8(&text)
            .ok()
            .and_then(|text| json::parse(text).ok())
            .ok_or_else(|| {
                InstallError::invalid(format!("Its {MANIFEST_FILE} isn't valid JSON."))
            })?;
        check_manifest(&raw, &self.built_in, PluginSource::User)
            .map_err(|refused| InstallError::invalid(refused.problem))
    }
}

impl Prepared {
    /// Puts the copy in its place. The one that was there stays when that fails. Whoever calls this
    /// has stopped the plugin and taken back its approval, or new code would run under the old one.
    pub fn swap_in(self) -> Result<PathBuf, InstallError> {
        let place = self.root.join(&self.id);
        let old = Litter(self.root.join(name(".old")));
        let failed = |error: io::Error| cannot_copy(&self.root, &error);
        let has_old = match fs::rename(&place, &old.0) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(failed(error)),
        };
        if let Err(error) = fs::rename(&self.staging.0, &place) {
            if has_old && let Err(error) = fs::rename(&old.0, &place) {
                tracing::error!("couldn't put {} back: {error}", place.display());
                std::mem::forget(old);
            }
            return Err(failed(error));
        }
        Ok(place.canonicalize()?)
    }
}

fn cannot_copy(root: &Path, error: &io::Error) -> InstallError {
    InstallError::io(format!(
        "Couldn't copy it into {}: {}.",
        root.display(),
        trouble::reason(error)
    ))
}

/// A name that nothing has, and that `sweep` knows.
fn name(kind: &str) -> String {
    format!("{kind}-{}", Uuid::new_v4().simple())
}

/// Takes away what an interrupted install or removal left.
pub fn sweep(root: &Path) -> Vec<String> {
    let entries = fs::read_dir(root).into_iter().flatten().flatten();
    let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
    let litter: Vec<_> = names.filter(|name| LITTER.is_match(name)).collect();
    for name in &litter {
        drop(Litter(root.join(name)));
    }
    litter
}

/// Whether Uncut put it there: it lies directly in Uncut's plugins folder.
pub fn is_removable(root: &Path, folder: &Folder) -> bool {
    let real = folder.path().and_then(|folder| folder.canonicalize().ok());
    let root = root.canonicalize().ok();
    root.is_some() && real.as_deref().and_then(Path::parent) == root.as_deref()
}

pub fn remove(root: &Path, folder: &Folder) -> Result<(), InstallError> {
    let path = folder.path().filter(|_| is_removable(root, folder));
    let path = path.ok_or_else(|| {
        InstallError::invalid("Uncut only removes plugins in its own plugins folder.")
    })?;
    let gone = root.join(name(".remove"));
    fs::rename(path.canonicalize()?, &gone)?;
    fs::remove_dir_all(&gone)?;
    Ok(())
}
