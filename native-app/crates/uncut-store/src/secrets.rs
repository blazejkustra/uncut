//! Where the user's keys are kept. Which place it is depends on the system.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Doesn't print itself.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// For the one request it is for.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str("Secret")
    }
}

/// In a sentence, without the secret.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SecretProblem(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretPlace {
    Keychain,
    File,
    Memory,
}

/// Every call may block, a Keychain even on the user.
pub trait SecretStore: Send + Sync {
    fn place(&self) -> SecretPlace;
    /// Without reading the secret.
    fn has(&self, name: &str) -> Result<bool, SecretProblem>;
    fn get(&self, name: &str) -> Result<Option<Secret>, SecretProblem>;
    fn set(&self, name: &str, secret: &Secret) -> Result<(), SecretProblem>;
    /// Nothing happens when there is none.
    fn remove(&self, name: &str) -> Result<(), SecretProblem>;
}

/// Gone with the program.
#[derive(Default)]
pub struct SecretsInMemory {
    secrets: Mutex<BTreeMap<String, Secret>>,
}

impl SecretsInMemory {
    fn secrets(&self) -> MutexGuard<'_, BTreeMap<String, Secret>> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for SecretsInMemory {
    fn place(&self) -> SecretPlace {
        SecretPlace::Memory
    }

    fn has(&self, name: &str) -> Result<bool, SecretProblem> {
        Ok(self.secrets().contains_key(name))
    }

    fn get(&self, name: &str) -> Result<Option<Secret>, SecretProblem> {
        Ok(self.secrets().get(name).cloned())
    }

    fn set(&self, name: &str, secret: &Secret) -> Result<(), SecretProblem> {
        self.secrets().insert(name.into(), secret.clone());
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), SecretProblem> {
        self.secrets().remove(name);
        Ok(())
    }
}

/// A file that only its user can read, for systems without a Keychain.
pub struct SecretFile {
    path: PathBuf,
    /// Held while the file is read, changed and written.
    changing: Mutex<()>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    version: u32,
    secrets: BTreeMap<String, String>,
}

const USER_ONLY: u32 = 0o600;
const OTHERS: u32 = 0o077;

impl SecretFile {
    pub fn at(path: PathBuf) -> Self {
        Self {
            path,
            changing: Mutex::default(),
        }
    }

    fn read(&self) -> Result<Kept, SecretProblem> {
        let metadata = match fs::symlink_metadata(&self.path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Kept::default()),
            metadata => metadata.map_err(|error| self.problem(&error))?,
        };
        if !metadata.is_file() {
            return Err(self.problem(&"it isn't a regular file"));
        }
        if metadata.permissions().mode() & OTHERS != 0 {
            let user_only = fs::Permissions::from_mode(USER_ONLY);
            fs::set_permissions(&self.path, user_only).map_err(|error| self.problem(&error))?;
            tracing::warn!("others could read {}: not any more", self.path.display());
        }
        let text = fs::read_to_string(&self.path).map_err(|error| self.problem(&error))?;
        serde_json::from_str(&text).map_err(|_| self.problem(&"it's damaged"))
    }

    fn change(&self, edit: impl FnOnce(&mut Kept)) -> Result<(), SecretProblem> {
        let _changing = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut kept = self.read()?;
        edit(&mut kept);
        kept.version = 1;
        let text =
            serde_json::to_string(&kept).map_err(|_| self.problem(&"it can't be written"))?;
        replace(&self.path, &text).map_err(|error| self.problem(&error))
    }

    fn problem(&self, reason: &dyn fmt::Display) -> SecretProblem {
        SecretProblem(format!("{}: {reason}", self.path.display()))
    }
}

/// The new file has its permissions before it has its text.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let temporary = folder.join(format!(".secrets.tmp-{}", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    let written = options
        .write(true)
        .create_new(true)
        .mode(USER_ONLY)
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written?;
    File::open(folder)?.sync_all()
}

impl SecretStore for SecretFile {
    fn place(&self) -> SecretPlace {
        SecretPlace::File
    }

    fn has(&self, name: &str) -> Result<bool, SecretProblem> {
        Ok(self.read()?.secrets.contains_key(name))
    }

    fn get(&self, name: &str) -> Result<Option<Secret>, SecretProblem> {
        Ok(self.read()?.secrets.remove(name).map(Secret))
    }

    fn set(&self, name: &str, secret: &Secret) -> Result<(), SecretProblem> {
        self.change(|kept| {
            kept.secrets.insert(name.into(), secret.0.clone());
        })
    }

    fn remove(&self, name: &str) -> Result<(), SecretProblem> {
        if !self.has(name)? {
            return Ok(());
        }
        self.change(|kept| {
            kept.secrets.remove(name);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keeps_secrets(store: &dyn SecretStore) {
        assert_eq!(store.has("openai"), Ok(false));
        assert_eq!(store.get("openai"), Ok(None));
        store.set("openai", &Secret::new("sk-1")).unwrap();
        store.set("google", &Secret::new("g-1")).unwrap();
        store.set("openai", &Secret::new("sk-2")).unwrap();
        assert_eq!(store.has("openai"), Ok(true));
        assert_eq!(store.get("openai"), Ok(Some(Secret::new("sk-2"))));
        store.remove("openai").unwrap();
        store.remove("openai").unwrap();
        assert_eq!(store.get("openai"), Ok(None));
        assert_eq!(store.get("google"), Ok(Some(Secret::new("g-1"))));
    }

    #[test]
    fn memory_and_file_keep_secrets() {
        let folder = tempfile::tempdir().unwrap();
        keeps_secrets(&SecretsInMemory::default());
        keeps_secrets(&SecretFile::at(folder.path().join("data/secrets.json")));
    }

    #[test]
    fn a_secret_never_prints_itself() {
        assert_eq!(format!("{:?}", Some(Secret::new("sk-1"))), "Some(Secret)");
    }

    #[test]
    fn only_the_user_reads_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("secrets.json");
        let store = SecretFile::at(path.clone());
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        store.set("openai", &Secret::new("sk-1")).unwrap();
        assert_eq!(mode(), USER_ONLY);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(store.has("openai").unwrap());
        assert_eq!(mode(), USER_ONLY);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_file_or_a_link_is_never_written_over() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("secrets.json");
        fs::write(&path, "sk-not-json").unwrap();
        let store = SecretFile::at(path.clone());
        let problem = store.set("openai", &Secret::new("sk-1")).unwrap_err();
        assert!(!problem.to_string().contains("sk-"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "sk-not-json");

        let link = folder.path().join("link.json");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(SecretFile::at(link).has("openai").is_err());
    }
}
