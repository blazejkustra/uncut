use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::cargo;
use crate::lock::MachineLock;

const LIMIT_BYTES: u64 = 12_000_000_000;
const GATE_PROFILE: &str = "debug";

pub fn run() -> anyhow::Result<()> {
    let target = target_folder()?;
    let total = folder_bytes(&target)?;
    println!("size: {} is {}", target.display(), gigabytes(total));
    for profile in profile_folders(&target)? {
        println!(
            "size:   {profile} {}",
            gigabytes(folder_bytes(&target.join(&profile))?)
        );
    }
    if total <= LIMIT_BYTES {
        return Ok(());
    }
    let _lock = MachineLock::acquire("xtask size", || false)?;
    clean_until_small(&target)?;
    println!("size: now {}", gigabytes(folder_bytes(&target)?));
    Ok(())
}

fn target_folder() -> anyhow::Result<PathBuf> {
    let metadata = cargo::metadata(&cargo::workspace_manifest(), cargo::MAC_TARGET)?;
    Ok(metadata.target_directory.into_std_path_buf())
}

fn clean_until_small(target: &Path) -> anyhow::Result<()> {
    for profile in profile_folders(target)? {
        if folder_bytes(target)? <= LIMIT_BYTES {
            return Ok(());
        }
        println!("size: cleaning {profile}");
        clean(&["clean", "--profile", profile_name(&profile)])?;
    }
    if folder_bytes(target)? > LIMIT_BYTES {
        println!("size: cleaning everything");
        clean(&["clean"])?;
    }
    Ok(())
}

fn clean(args: &[&str]) -> anyhow::Result<()> {
    let status = cargo::command(args).status()?;
    if !status.success() {
        bail!("cargo {} ended with {status}", args.join(" "));
    }
    Ok(())
}

fn profile_name(folder: &str) -> &str {
    if folder == GATE_PROFILE {
        "dev"
    } else {
        folder
    }
}

fn profile_folders(target: &Path) -> anyhow::Result<Vec<String>> {
    let mut profiles = Vec::new();
    for entry in entries(target)? {
        if entry.path().join(".cargo-lock").is_file() {
            profiles.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    profiles.sort_by_key(|name| (name == GATE_PROFILE, name.clone()));
    Ok(profiles)
}

fn folder_bytes(folder: &Path) -> anyhow::Result<u64> {
    let mut counted = HashSet::new();
    let mut waiting = vec![folder.to_path_buf()];
    let mut bytes = 0;
    while let Some(folder) = waiting.pop() {
        for entry in entries(&folder)? {
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if metadata.is_dir() {
                waiting.push(entry.path());
            }
            if counted.insert((metadata.dev(), metadata.ino())) {
                bytes += metadata.blocks() * 512;
            }
        }
    }
    Ok(bytes)
}

fn entries(folder: &Path) -> anyhow::Result<Vec<fs::DirEntry>> {
    match fs::read_dir(folder) {
        Ok(entries) => Ok(entries.collect::<Result<_, _>>()?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error).with_context(|| format!("reading {}", folder.display())),
    }
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / 1e9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hard_link_counts_once() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        fs::write(&file, vec![1; 100_000]).unwrap();
        let alone = folder_bytes(folder.path()).unwrap();
        fs::hard_link(&file, folder.path().join("b")).unwrap();
        assert!(alone >= 100_000);
        assert_eq!(folder_bytes(folder.path()).unwrap(), alone);
    }

    #[test]
    fn the_gate_profile_is_cleaned_last() {
        let target = tempfile::tempdir().unwrap();
        for profile in ["debug", "release", "dist"] {
            let folder = target.path().join(profile);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join(".cargo-lock"), "").unwrap();
        }
        fs::create_dir(target.path().join("doc")).unwrap();
        assert_eq!(
            profile_folders(target.path()).unwrap(),
            ["dist", "release", "debug"]
        );
    }

    #[test]
    fn a_missing_target_folder_is_empty() {
        let parent = tempfile::tempdir().unwrap();
        assert_eq!(folder_bytes(&parent.path().join("target")).unwrap(), 0);
    }
}
