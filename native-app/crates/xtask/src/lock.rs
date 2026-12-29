use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};

const MACHINE_LOCK: &str = "/tmp/uncut-native.lock";
const RETRY: Duration = Duration::from_secs(10);
const STALE: Duration = Duration::from_secs(40 * 60);

pub struct MachineLock {
    folder: PathBuf,
}

impl MachineLock {
    pub fn acquire(purpose: &str, interrupted: impl Fn() -> bool) -> anyhow::Result<Self> {
        let folder = Path::new(MACHINE_LOCK);
        let mut announced = false;
        loop {
            if let Some(lock) = Self::try_at(folder, purpose)? {
                return Ok(lock);
            }
            if !announced {
                println!("{}", describe_holder(folder));
                announced = true;
            }
            wait_unless_interrupted(&interrupted)?;
        }
    }

    fn try_at(folder: &Path, purpose: &str) -> anyhow::Result<Option<Self>> {
        match fs::create_dir(folder) {
            Ok(()) => {
                let lock = Self {
                    folder: folder.to_path_buf(),
                };
                let owner = format!("{purpose}, pid {}\n", std::process::id());
                fs::write(owner_file(folder), owner).context("writing the lock's owner")?;
                Ok(Some(lock))
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(None),
            Err(error) => Err(error).context("taking the machine lock"),
        }
    }
}

impl Drop for MachineLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(owner_file(&self.folder));
        if let Err(error) = fs::remove_dir(&self.folder) {
            eprintln!("could not release {}: {error}", self.folder.display());
        }
    }
}

fn owner_file(folder: &Path) -> PathBuf {
    folder.with_extension("lock.owner")
}

fn describe_holder(folder: &Path) -> String {
    let owner = fs::read_to_string(owner_file(folder)).unwrap_or_default();
    let owner = match owner.trim() {
        "" => "an unnamed owner",
        name => name,
    };
    let age = fs::metadata(folder)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .unwrap_or_default();
    let advice = if age > STALE {
        ". It may be stale: check that the owner is gone, then remove it by hand"
    } else {
        ""
    };
    format!(
        "waiting for {}, held by {owner} for {} min{advice}",
        folder.display(),
        age.as_secs() / 60
    )
}

fn wait_unless_interrupted(interrupted: &impl Fn() -> bool) -> anyhow::Result<()> {
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while waited < RETRY {
        if interrupted() {
            bail!("interrupted while waiting for the machine lock");
        }
        std::thread::sleep(step);
        waited += step;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_holder_at_a_time() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("machine.lock");
        let first = MachineLock::try_at(&folder, "first").unwrap();
        assert!(first.is_some());
        assert!(MachineLock::try_at(&folder, "second").unwrap().is_none());
        assert!(describe_holder(&folder).contains("held by first, pid"));
        drop(first);
        assert!(!folder.exists());
        assert!(!owner_file(&folder).exists());
        assert!(MachineLock::try_at(&folder, "second").unwrap().is_some());
    }

    #[test]
    fn owner_file_sits_beside_the_machine_lock() {
        assert_eq!(
            owner_file(Path::new(MACHINE_LOCK)),
            Path::new("/tmp/uncut-native.lock.owner")
        );
    }
}
