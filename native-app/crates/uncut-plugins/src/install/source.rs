//! Where a plugin can be installed from.

use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::text::{first_units, trim};

use super::InstallError;

static ADDRESS: LazyLock<Regex> = LazyLock::new(|| compiled(r"(?i)^(https|ssh|git|file)://\S+$"));
/// `user@host:path`
static SSH_SHORT: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"^[A-Za-z0-9._-]+@[A-Za-z0-9.-]+:[^\s-]\S*$"));
static SCHEME: LazyLock<Regex> = LazyLock::new(|| compiled(r"(?i)^[a-z][a-z0-9+.-]*:"));
static BRANCH: LazyLock<Regex> = LazyLock::new(|| compiled(r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,199}$"));

fn compiled(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is a constant")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Folder(PathBuf),
    /// The address of a repository.
    Git(String),
}

impl Source {
    pub fn read(written: &str) -> Result<Self, InstallError> {
        let written = trim(written);
        if written.is_empty() {
            return Err(InstallError::invalid("Choose a folder or paste a git URL."));
        }
        if ADDRESS.is_match(written) || SSH_SHORT.is_match(written) {
            return Ok(Self::Git(written.to_string()));
        }
        if SCHEME.is_match(written) {
            let scheme = written.split(':').next().unwrap_or_default();
            return Err(InstallError::invalid(format!(
                "Uncut installs plugins from a folder or a git URL starting with https://, \
                 ssh://, git:// or file://, not {scheme}."
            )));
        }
        let path = Path::new(written);
        if !path.is_absolute() {
            return Err(InstallError::invalid(
                "Give the folder's full path (starting with /) or a git URL.",
            ));
        }
        Ok(Self::Folder(without_dots(path)))
    }
}

fn without_dots(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            other => plain.push(other),
        }
    }
    plain
}

/// The name of a branch or a tag.
pub fn check_branch(written: Option<&str>) -> Result<Option<String>, InstallError> {
    let name = trim(written.unwrap_or_default());
    if name.is_empty() {
        return Ok(None);
    }
    let is_name = BRANCH.is_match(name)
        && !name.contains("..")
        && !name.ends_with('/')
        && !name.ends_with(".lock");
    if is_name {
        return Ok(Some(name.to_string()));
    }
    Err(InstallError::invalid(format!(
        "\"{}\" isn't a branch or tag name.",
        first_units(name, 80)
    )))
}
